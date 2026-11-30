import {
  useEffect,
  useLayoutEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import type { ModelSetup, ModelSetupDraft } from "../shared";
import { Dialog } from "./parts";
import {
  reasoningLabel,
  reasoningOptions,
  reasoningValue,
} from "./composer-reasoning";
import "./model-management.css";

type Snapshot = ModelSetup;
type Profile = Snapshot["profiles"][number];
type Protocol = ModelSetupDraft["protocol"];
type Auth = ModelSetupDraft["auth"]["kind"];
type Mode = "create" | "service" | "model";
type Target = {
  mode: Mode;
  serviceId?: string;
  profileId?: string;
  backend?: string;
};
type Provider = Snapshot["providers"][number];
type Service = Snapshot["services"][number];
type Notice = { kind: "error" | "info"; text: string };
type Fields = {
  backend: string;
  baseUrl: string;
  serviceName: string;
  model: string;
  displayName: string;
  protocol: Protocol;
  auth: Auth;
  variable: string;
  reasoningDialect: string;
  reasoningLevels: string[];
  contextWindowTokens: string;
  maxOutputTokens: string;
  makeDefault: boolean;
};

const protocolLabel: Record<Protocol, string> = {
  responses: "Responses",
  chat_completions: "Chat Completions",
};
// Editing declares what this actual service supports; nothing is enabled here by default.
const responsesLevels = [
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
];
const chatReasoning: Record<string, { label: string; levels: string[] }> = {
  deepseek: { label: "DeepSeek", levels: ["low", "high", "max"] },
  glm: { label: "GLM", levels: ["low", "high", "max"] },
  minimax: {
    label: "MiniMax",
    levels: ["low", "medium", "high", "xhigh", "max"],
  },
  mimo: { label: "MiMo", levels: [] },
};
const credentialLabel: Record<string, string> = {
  env_missing: "缺少环境凭据",
  unverified: "找到凭据 · 未测试",
  not_required: "无需凭据 · 未测试",
  unknown: "凭据待确认",
  protected_configured: "系统凭据已配置 · 未验证",
};

function code(error: unknown) {
  const raw = error instanceof Error ? error.message : String(error);
  return raw.match(
    /\b(?:invalid_model_setup|shared_service_confirmation|protected_credential_unsupported|credential_scope_changed|credential_storage|backup_unavailable|probe_destination|probe_profile|probe_credential|probe_failed|version_conflict|confirmation_cancelled|model_setup_busy|protected_path|config_unavailable)\b/,
  )?.[0];
}

function issue(error: unknown): Notice {
  const key = code(error);
  const mapped: Record<string, string> = {
    invalid_model_setup:
      "无法保存这些设置。请核对地址、协议、模型 ID 和容量参数。",
    shared_service_confirmation:
      "这项修改也会影响使用同一接入的其他模型，需要在确认窗口中确认。",
    protected_credential_unsupported:
      "这台电脑暂不支持在 CBA 保存本机凭据。可改用环境变量。",
    credential_scope_changed:
      "API 地址变了。请重新明确选择该地址的凭据来源，不能沿用旧地址的凭据。",
    credential_storage:
      "未能保存本机凭据。配置未提交；请检查系统凭据存储后重试。",
    backup_unavailable: "没有可恢复的有效备份。当前文件未被覆盖。",
    probe_destination:
      "API 地址不符合连接要求。远程服务请使用 HTTPS。本机 HTTP 使用 127.0.0.1 或 [::1]。未发送请求。",
    probe_profile: "这个模型已不存在或不能测试。请重新读取当前配置。",
    probe_credential: "测试没有通过凭据准备。请核对接入的认证设置。",
    probe_failed:
      "未能从模型收到有效回复。请核对凭据、API 地址、协议和模型 ID；配置未改动。",
    version_conflict:
      "另一个客户端更新了设置。已保留表单；请读取最新配置、核对后再保存。",
    confirmation_cancelled: "已取消。未提交更改。",
    model_setup_busy: "已有另一项模型设置操作在进行，请稍候再试。",
    protected_path: "此位置的配置受保护，不能从桌面写入。",
    config_unavailable: "暂时无法读取本机配置。原文件未改动，请稍后重试。",
  };
  return {
    kind: key === "confirmation_cancelled" ? "info" : "error",
    text: (key && mapped[key]) || "未能完成此操作。已保留当前界面，请重试。",
  };
}

function initialFields(s: Snapshot, target: Target): Fields {
  const service = s.services.find((row) => row.id === target.serviceId);
  const profile = s.profiles.find((row) => row.id === target.profileId);
  const provider =
    s.providers.find(
      (row) => row.backend === (service?.backend ?? target.backend),
    ) ??
    s.providers.find((row) => row.backend === "custom") ??
    s.providers[0];
  return {
    backend: service?.backend ?? provider?.backend ?? "",
    baseUrl: service?.baseUrl ?? "",
    serviceName: service?.displayName ?? "",
    model: profile?.model ?? "",
    displayName: profile?.displayName ?? "",
    protocol:
      profile?.protocol === "responses" ||
      profile?.protocol === "chat_completions"
        ? profile.protocol
        : ((provider?.protocols[0] ?? "responses") as Protocol),
    auth: service
      ? "keep"
      : provider?.backend === "custom"
        ? "none"
        : s.protectedStorage
          ? "protected"
          : "environment",
    variable: "",
    reasoningDialect: service?.reasoningDialect ?? "",
    reasoningLevels:
      profile?.protocol === "responses"
        ? profile.reasoningSource === "declared"
          ? (profile.reasoningLevels ?? [])
          : []
        : (service?.reasoningLevels ?? []),
    // Imperative edits preserve the existing authority-side budget policy
    // unless these fields are explicitly entered.
    contextWindowTokens: profile?.contextWindowTokens?.toString() ?? "",
    maxOutputTokens: profile?.maxOutputTokens?.toString() ?? "",
    makeDefault: !s.profiles.length,
  };
}

function ModelEditor({
  target,
  snapshot,
  busy,
  save,
  cancel,
  reload,
  feedback,
}: {
  target: Target;
  snapshot: Snapshot;
  busy: boolean;
  save: (
    version: string,
    edit: ModelSetupDraft,
  ) => Promise<{ ok: boolean; conflict: boolean }>;
  cancel: () => void;
  reload: () => Promise<Snapshot | undefined>;
  feedback?: Notice;
}) {
  const [fields, set] = useState(() => initialFields(snapshot, target));
  const [version, setVersion] = useState(snapshot.version);
  const [conflict, setConflict] = useState(false);
  const [retired, setRetired] = useState(false);
  const [formError, setFormError] = useState("");
  const touched = useRef(new Set<keyof Fields>());
  const first = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (
      touched.current.size ||
      conflict ||
      retired ||
      snapshot.version === version
    )
      return;
    // A clean, still-open editor may adopt a local refresh. Never silently
    // renew the CAS token for a draft with any user edits.
    if (
      snapshot.status === "invalid" ||
      (target.serviceId &&
        !snapshot.services.some((s) => s.id === target.serviceId)) ||
      (target.profileId &&
        !snapshot.profiles.some((p) => p.id === target.profileId))
    ) {
      setRetired(true);
      setFormError("原接入或模型已不可编辑。请返回列表，从最新配置重新开始。");
    } else {
      set(initialFields(snapshot, target));
      setVersion(snapshot.version);
    }
  }, [snapshot, target, version, conflict, retired]);
  const loadedProvider = snapshot.providers.find(
    (p) => p.backend === fields.backend,
  );
  const service = snapshot.services.find((row) => row.id === target.serviceId);
  const existingModel = !!target.profileId;
  const editsService = target.mode !== "model";
  const customResponses =
    fields.backend === "custom" &&
    fields.protocol === "responses" &&
    target.mode !== "service";
  const customChat =
    fields.backend === "custom" &&
    fields.protocol === "chat_completions" &&
    editsService;
  const offeredLevels = customResponses
    ? responsesLevels
    : (chatReasoning[fields.reasoningDialect]?.levels ?? []);
  const changedReasoning =
    (customResponses || customChat) &&
    (touched.current.has("reasoningLevels") ||
      touched.current.has("reasoningDialect"));
  useLayoutEffect(() => {
    first.current
      ?.querySelector<HTMLElement>(
        "input:not(:disabled):not([readonly]),select:not(:disabled)",
      )
      ?.focus({ preventScroll: true });
  }, []);
  function update<K extends keyof Fields>(key: K, value: Fields[K]) {
    setFormError("");
    touched.current.add(key);
    set((previous) => ({ ...previous, [key]: value }));
  }
  function protocol(value: Protocol) {
    if (value === fields.protocol) return;
    update("protocol", value);
    update(
      "reasoningDialect",
      value === "chat_completions" ? (service?.reasoningDialect ?? "") : "",
    );
    update(
      "reasoningLevels",
      value === "chat_completions" ? (service?.reasoningLevels ?? []) : [],
    );
  }
  async function rebase() {
    const next = await reload();
    if (!next) return;
    // A deleted target cannot be recreated by replaying a stale form.
    if (
      next.status === "invalid" ||
      (target.serviceId &&
        !next.services.some((s) => s.id === target.serviceId)) ||
      (target.profileId &&
        !next.profiles.some((p) => p.id === target.profileId))
    ) {
      setRetired(true);
      setFormError("原接入或模型已不可编辑。请返回列表，从最新配置重新开始。");
      return;
    }
    const baseline = initialFields(next, target);
    set((previous) => {
      for (const k of Object.keys(baseline) as Array<keyof Fields>) {
        if (touched.current.has(k) && k !== "variable") {
          // Both objects have this exact indexed field shape.
          Object.assign(baseline, { [k]: previous[k] });
        }
      }
      return baseline;
    });
    setVersion(next.version);
    setConflict(false);
    setFormError(
      "已读取最新版本并保留你改过的字段。请核对后再保存。环境变量名称需要重新输入。",
    );
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || conflict || retired || !fields.model.trim() || !loadedProvider)
      return;
    const editedEndpoint = touched.current.has("baseUrl");
    if (
      editsService &&
      fields.backend === "custom" &&
      (target.mode === "create" || editedEndpoint) &&
      !fields.baseUrl.trim()
    ) {
      setFormError("请输入自定义接入的 API 地址。");
      return;
    }
    if (
      editsService &&
      fields.baseUrl.trim() &&
      (editedEndpoint || target.mode === "create")
    ) {
      try {
        const url = new URL(fields.baseUrl.trim());
        if (url.username || url.password || url.search || url.hash)
          throw new Error("contains disallowed URL components");
      } catch {
        setFormError(
          "只填 API 地址，不要在地址里写账号、密钥、查询参数或片段。",
        );
        return;
      }
    }
    if (editsService && editedEndpoint && fields.auth === "keep") {
      setFormError("更改 API 地址时，请明确选择该地址的凭据来源。");
      return;
    }
    const numeric = (key: "contextWindowTokens" | "maxOutputTokens") =>
      touched.current.has(key) && fields[key] ? Number(fields[key]) : undefined;
    const draft: ModelSetupDraft = {
      profileId: target.profileId,
      serviceId: target.serviceId,
      backend: fields.backend,
      baseUrl:
        editsService && (editedEndpoint || target.mode === "create")
          ? fields.baseUrl.trim() || undefined
          : undefined,
      serviceName:
        editsService &&
        (touched.current.has("serviceName") || target.mode === "create")
          ? fields.serviceName.trim() || undefined
          : undefined,
      model: fields.model.trim(),
      displayName:
        touched.current.has("displayName") || !existingModel
          ? fields.displayName.trim() || undefined
          : undefined,
      protocol: fields.protocol,
      auth:
        editsService && fields.auth === "environment"
          ? { kind: "environment", variable: fields.variable.trim() }
          : {
              kind:
                editsService && fields.auth !== "environment"
                  ? fields.auth
                  : "keep",
            },
      ...(changedReasoning
        ? {
            reasoningDialect: customChat
              ? fields.reasoningDialect || undefined
              : undefined,
            reasoningLevels: offeredLevels.filter((level) =>
              fields.reasoningLevels.includes(level),
            ),
          }
        : {}),
      contextWindowTokens: numeric("contextWindowTokens"),
      maxOutputTokens: numeric("maxOutputTokens"),
      makeDefault: fields.makeDefault || undefined,
    };
    setFormError("");
    const outcome = await save(version, draft);
    if (!outcome.ok && outcome.conflict) setConflict(true);
  }
  const title =
    target.mode === "create"
      ? "连接服务"
      : target.mode === "service"
        ? "配置连接与凭据"
        : existingModel
          ? "编辑模型"
          : "添加模型";
  const includeModel = target.mode !== "service" || !existingModel;
  const fixedProvider = fields.backend !== "custom";
  const layoutAdvanced = (
    <>
      {(customResponses || customChat) && (
        <details
          className="model-service-editor"
          data-testid="model-setup-reasoning"
        >
          <summary>声明服务支持的思考等级（可选）</summary>
          {customChat && (
            <label className="model-field">
              方言
              <select
                value={fields.reasoningDialect}
                onChange={(event) => {
                  update("reasoningDialect", event.target.value);
                  update("reasoningLevels", []);
                }}
              >
                <option value="">通用 Chat Completions</option>
                {Object.entries(chatReasoning).map(([key, choice]) => (
                  <option key={key} value={key}>
                    {choice.label}
                  </option>
                ))}
              </select>
            </label>
          )}
          {offeredLevels.length ? (
            <fieldset className="custom-reasoning-levels">
              <legend>支持的等级</legend>
              {offeredLevels.map((level) => (
                <label className="model-check" key={level}>
                  <input
                    type="checkbox"
                    checked={fields.reasoningLevels.includes(level)}
                    data-testid={`model-setup-effort-${level}`}
                    onChange={(event) =>
                      update(
                        "reasoningLevels",
                        event.target.checked
                          ? [...fields.reasoningLevels, level]
                          : fields.reasoningLevels.filter(
                              (item) => item !== level,
                            ),
                      )
                    }
                  />
                  {reasoningLabel(level)}
                </label>
              ))}
            </fieldset>
          ) : customChat && fields.reasoningDialect === "mimo" ? (
            <p className="model-help">此格式只有开关，不支持数值档位。</p>
          ) : null}
          {customChat && (
            <p className="model-help">
              方言属于服务，修改会影响使用同一服务的模型。
            </p>
          )}
        </details>
      )}
      {includeModel && (
        <details className="model-service-editor">
          <summary>容量设置（可选）</summary>
          <div className="model-form-grid">
            <label className="model-field">
              上下文窗口（tokens）
              <input
                type="number"
                min={2}
                step={1}
                inputMode="numeric"
                value={fields.contextWindowTokens}
                onChange={(e) => update("contextWindowTokens", e.target.value)}
              />
            </label>
            <label className="model-field">
              最大输出（tokens）
              <input
                type="number"
                min={1}
                step={1}
                inputMode="numeric"
                value={fields.maxOutputTokens}
                onChange={(e) => update("maxOutputTokens", e.target.value)}
              />
            </label>
          </div>
          <p className="model-help">
            留空使用 CBA 自身的配置，不代表服务商容量。未改动的值保持原样。
          </p>
        </details>
      )}
    </>
  );
  return (
    <form
      className="model-editor"
      ref={first}
      onSubmit={(e) => void submit(e)}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (!busy) cancel();
        }
      }}
      data-testid="model-setup-form"
    >
      <div className="model-editor-body">
        <fieldset className="model-configuration" disabled={busy || retired}>
          {editsService && (
            <section className="model-editor-section">
              <h4>{title}</h4>
              {target.mode === "create" && (
                <label className="model-field">
                  名称（可选）
                  <input
                    data-testid="model-setup-service-name"
                    value={fields.serviceName}
                    onChange={(e) => update("serviceName", e.target.value)}
                    maxLength={160}
                    placeholder={loadedProvider?.label || "例如：本地模型"}
                  />
                </label>
              )}
              <label className="model-field">
                API 端点
                <input
                  data-testid="model-setup-endpoint"
                  required={!fixedProvider && target.mode === "create"}
                  readOnly={fixedProvider}
                  type="url"
                  autoComplete="off"
                  spellCheck={false}
                  value={
                    fixedProvider
                      ? fields.baseUrl || loadedProvider?.baseUrl || ""
                      : fields.baseUrl
                  }
                  placeholder="https://…/v1"
                  onChange={(e) => update("baseUrl", e.target.value)}
                  maxLength={1024}
                />
              </label>
              <label className="model-field">
                凭据
                <select
                  data-testid="model-setup-auth"
                  value={fields.auth}
                  onChange={(e) => update("auth", e.target.value as Auth)}
                >
                  {service && <option value="keep">保留已有凭据</option>}
                  {snapshot.protectedStorage && (
                    <option value="protected">设置 API Key</option>
                  )}
                  <option value="environment">绑定环境变量</option>
                  {!fixedProvider && <option value="none">无需凭据</option>}
                </select>
              </label>
              {fields.auth === "environment" && (
                <label className="model-field">
                  环境变量名称
                  <input
                    data-testid="model-setup-environment"
                    required
                    autoComplete="off"
                    spellCheck={false}
                    pattern="[A-Za-z_][A-Za-z0-9_]*"
                    maxLength={128}
                    value={fields.variable}
                    placeholder="例如：OPENAI_API_KEY"
                    onChange={(e) => update("variable", e.target.value)}
                  />
                  <small>只填变量名，不填密钥。变量须在应用启动时可见。</small>
                </label>
              )}
              {fields.auth === "protected" && (
                <p className="model-help">
                  保存时在系统凭据窗口输入 API Key，不在此页面输入。
                </p>
              )}
              {target.mode === "service" && existingModel && (
                <>
                  <label className="model-field">
                    名称（可选）
                    <input
                      data-testid="model-setup-service-name"
                      value={fields.serviceName}
                      onChange={(e) => update("serviceName", e.target.value)}
                      maxLength={160}
                      placeholder={loadedProvider?.label || "例如：本地模型"}
                    />
                  </label>
                  <p className="model-help">
                    模型配置保持不变。地址和凭据由同服务的模型共用。
                  </p>
                </>
              )}
            </section>
          )}
          {includeModel && (
            <section className="model-editor-section">
              <h4>{editsService ? "第一个模型" : title}</h4>
              <label className="model-field">
                协议
                <select
                  data-testid="model-setup-protocol"
                  value={fields.protocol}
                  onChange={(e) => protocol(e.target.value as Protocol)}
                >
                  {(loadedProvider?.protocols ?? []).map((p) => (
                    <option key={p} value={p}>
                      {protocolLabel[p]}
                    </option>
                  ))}
                </select>
              </label>
              <div className="model-form-grid">
                <label className="model-field">
                  模型 ID
                  <input
                    data-testid="model-setup-model-id"
                    required
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={256}
                    value={fields.model}
                    onChange={(e) => update("model", e.target.value)}
                    placeholder="服务提供的模型或部署 ID"
                  />
                </label>
                <label className="model-field">
                  显示名称（可选）
                  <input
                    data-testid="model-setup-display-name"
                    value={fields.displayName}
                    maxLength={160}
                    onChange={(e) => update("displayName", e.target.value)}
                    placeholder="在模型选择列表中显示"
                  />
                </label>
              </div>
              <label className="model-check">
                <input
                  data-testid="model-setup-make-default"
                  type="checkbox"
                  checked={fields.makeDefault}
                  onChange={(e) => update("makeDefault", e.target.checked)}
                  disabled={!snapshot.profiles.length}
                />
                {!snapshot.profiles.length
                  ? "首个模型设为共享默认"
                  : "设为共享默认模型"}
              </label>
            </section>
          )}
          {layoutAdvanced}
        </fieldset>
      </div>
      <footer className="model-editor-footer">
        {formError && (
          <p className="model-error" role="alert">
            {formError}
          </p>
        )}
        {conflict && !retired && (
          <div className="model-shared-warning">
            <p>配置已在其他客户端更新，草稿仍保留。</p>
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={() => void rebase()}
            >
              读取最新配置并保留修改
            </button>
          </div>
        )}
        <Feedback notice={feedback} />
        <div className="model-actions model-editor-actions">
          <button
            type="button"
            className="plain"
            disabled={busy}
            onClick={cancel}
          >
            取消
          </button>
          <button
            type="submit"
            className="secondary"
            data-testid="model-setup-save"
            disabled={busy || conflict || retired}
          >
            {busy
              ? "正在处理…"
              : target.mode === "create"
                ? "保存服务与模型"
                : target.mode === "service"
                  ? "保存连接设置"
                  : "保存模型"}
          </button>
        </div>
      </footer>
    </form>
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
  serviceName,
  profiles,
  searchKey,
  children,
}: {
  serviceName: string;
  profiles: Profile[];
  searchKey: string;
  children: (profile: Profile) => ReactNode;
}) {
  const id = useId();
  const [collapsedAt, setCollapsedAt] = useState<string>();
  const expanded = collapsedAt !== searchKey;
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
          <span aria-hidden="true">{expanded ? "▾" : "▸"}</span> {serviceName}
        </button>
      </div>
      <div id={`${id}-models`} hidden={!expanded}>
        <ul>{profiles.map(children)}</ul>
      </div>
    </section>
  );
}

function Feedback({ notice }: { notice?: Notice }) {
  return notice ? (
    <p
      data-testid="model-setup-notice"
      className={
        notice.kind === "error"
          ? "model-error model-feedback"
          : "model-notice model-feedback"
      }
      role={notice.kind === "error" ? "alert" : "status"}
    >
      {notice.text}
    </p>
  ) : null;
}

function CustomServiceDialog({
  busy,
  close,
  children,
}: {
  busy: boolean;
  close: () => void;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => {
      if (node?.open) node.close();
    };
  }, []);
  return (
    <dialog
      className="model-custom-dialog"
      ref={dialog}
      aria-labelledby={title}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) close();
      }}
    >
      <header>
        <h3 id={title}>添加自定义服务</h3>
      </header>
      {children}
    </dialog>
  );
}

const authLabel: Record<Service["authKind"], string> = {
  none: "免密钥",
  environment: "环境变量",
  protected: "API Key",
  account: "账号授权",
};

export function ModelManagement({
  projectId,
  fromSettings = false,
  embedded = false,
  close,
  accepted,
  onExitBlockedChange,
  refreshVersion,
}: {
  projectId?: string;
  fromSettings?: boolean;
  embedded?: boolean;
  close: () => void;
  accepted: (state: Snapshot) => void;
  onExitBlockedChange?: (blocked: boolean) => void;
  refreshVersion?: string;
}) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [category, setCategory] = useState<"models" | "services">("models");
  const [target, setTarget] = useState<Target>();
  const [filter, setFilter] = useState("");
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState(true);
  const alive = useRef(true);
  const active = useRef(false);
  const refreshSeen = useRef(refreshVersion);
  const origin = useRef<HTMLElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const customDialog = target?.mode === "create" && target.backend === "custom";
  const display = (state: Snapshot) => {
    setSnapshot(state);
    accepted(state);
  };
  const update = async <T,>(
    action: () => Promise<T>,
    apply: (result: T) => void,
    explicit = true,
  ) => {
    if (active.current) return;
    active.current = true;
    if (explicit) onExitBlockedChange?.(true);
    setBusy(true);
    setNotice(undefined);
    try {
      const result = await action();
      if (alive.current) apply(result);
      return { result } as const;
    } catch (error) {
      if (alive.current) setNotice(issue(error));
      return { error } as const;
    } finally {
      active.current = false;
      if (explicit) onExitBlockedChange?.(false);
      if (alive.current) setBusy(false);
    }
  };
  const reload = async () => {
    const result = await update(
      () => window.cba.modelSettings(projectId),
      display,
      false,
    );
    return result?.result;
  };
  useEffect(() => {
    alive.current = true;
    void reload();
    return () => {
      alive.current = false;
    };
    // Same read-only, versioned source as the existing Model Management page.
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
    // Triggered only by an explicit sibling settings write, deferred until
    // any in-flight local read or operation has released the single owner.
  }, [refreshVersion, busy]);
  const isTarget = (value: Target) =>
    target?.mode === value.mode &&
    target?.serviceId === value.serviceId &&
    target?.profileId === value.profileId &&
    target?.backend === value.backend;
  const start = (value: Target, element: HTMLElement) => {
    if (busy) return;
    if (isTarget(value)) {
      stopEditing();
      return;
    }
    origin.current = element;
    setNotice(undefined);
    setTarget(value);
  };
  const stopEditing = (afterSave = false) => {
    setTarget(undefined);
    if (!afterSave) setNotice(undefined);
    requestAnimationFrame(() => {
      const el = origin.current;
      if (el?.isConnected && !el.closest("[hidden]"))
        el.focus({ preventScroll: true });
      else
        root.current
          ?.querySelector<HTMLElement>(
            '.model-section-switcher [aria-pressed="true"]',
          )
          ?.focus({ preventScroll: true });
    });
  };
  const leave = () => {
    if (active.current) return;
    if (target) stopEditing();
    else close();
  };
  const save = async (version: string, draft: ModelSetupDraft) => {
    const result = await update(
      () => window.cba.saveModelSetup(projectId, version, draft),
      (state) => {
        display(state);
        setNotice({ kind: "info", text: "已保存模型与服务设置。" });
        stopEditing(true);
      },
    );
    return {
      ok: !!result?.result,
      conflict: code(result?.error) === "version_conflict",
    };
  };
  const canManage = snapshot && snapshot.status !== "invalid";
  const profiles = snapshot?.profiles ?? [];
  const serviceFor = (p: Profile) =>
    snapshot?.services.find((s) => s.id === p.service);
  const serviceLabel = (service: Service) =>
    service.displayName ||
    snapshot?.providers
      .find((provider) => provider.backend === service.backend)
      ?.label.replace(/ SDK$/, "") ||
    (service.authKind === "account" ? "ChatGPT" : service.id);
  const mainProfile = profiles.find((p) => p.id === snapshot?.defaultProfile);
  const mainEffort = reasoningValue(mainProfile?.reasoning);
  const mainEfforts = reasoningOptions(mainProfile);
  const updateProfile = (id: string) => {
    if (!canManage || !id) return;
    void update(
      async () => {
        await window.cba.setProfile(projectId, id, snapshot.version);
        return window.cba.modelSettings(projectId);
      },
      (state) => {
        display(state);
        setNotice({
          kind: "info",
          text: "已更新共享默认模型。不会替换已经连接的会话。",
        });
      },
    );
  };
  const updateReasoning = (value: string) => {
    if (!canManage || !mainProfile || !mainEfforts.includes(value)) return;
    void update(
      async () => {
        await window.cba.setReasoning(
          projectId,
          mainProfile.id,
          value,
          snapshot.version,
        );
        return window.cba.modelSettings(projectId);
      },
      (state) => {
        display(state);
        setNotice({
          kind: "info",
          text: "已更新此配置的思考等级，进行中的一轮不受影响。",
        });
      },
    );
  };
  const probe = (id: string) => {
    if (!canManage) return;
    void update(
      () => window.cba.probeModel(projectId, id, snapshot.version),
      (r) => {
        if (r.status === "passed" && r.profileId === id)
          setNotice({
            kind: "info",
            text: "这次测试已收到有效回复。设置和对话记录未改动。",
          });
        else
          setNotice({
            kind: "error",
            text: "没有可确认的测试结果。设置未改动。",
          });
      },
    );
  };
  const restore = () => {
    if (!snapshot?.canRestore) return;
    void update(
      () => window.cba.restoreModelConfig(projectId, snapshot.version),
      (state) => {
        display(state);
        setNotice({ kind: "info", text: "已恢复最近一份有效配置。" });
      },
    );
  };
  const words = filter.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const groups = (snapshot?.services ?? [])
    .filter((service) => service.visible)
    .flatMap((service) => {
      const serviceName = serviceLabel(service);
      const members = profiles.filter(
        (profile) =>
          profile.service === service.id &&
          words.every((word) =>
            `${serviceName} ${profile.displayName || ""} ${profile.model}`
              .toLocaleLowerCase()
              .includes(word),
          ),
      );
      return members.length ? [{ service, serviceName, members }] : [];
    });
  const editor = (value: Target, inDialog = false) =>
    snapshot ? (
      <ModelEditor
        key={JSON.stringify(value)}
        target={value}
        snapshot={snapshot}
        busy={busy}
        save={save}
        reload={reload}
        cancel={() => stopEditing()}
        feedback={inDialog ? notice : undefined}
      />
    ) : null;
  const serviceConfigured = (service: Service) =>
    service.credentialStatus === "protected_configured" ||
    service.credentialStatus === "not_required" ||
    service.credentialStatus === "unverified";
  const dropdownLabel = (profile: Profile) => {
    const name = profile.displayName || profile.model;
    const duplicates = profiles.filter(
      (row) => (row.displayName || row.model) === name,
    );
    const service = serviceFor(profile);
    const disambiguator =
      duplicates.length < 2
        ? ""
        : ` · ${service ? serviceLabel(service) : profile.id}${duplicates.filter((row) => row.service === profile.service).length > 1 ? ` · ${profile.id}` : ""}`;
    return `${name}${disambiguator}${profile.credentialStatus === "env_missing" ? "（缺凭据）" : ""}`;
  };

  const renderService = (service: Service) => {
    const members = profiles.filter((p) => p.service === service.id);
    const provider = snapshot?.providers.find(
      (row) => row.backend === service.backend,
    );
    const editable =
      service.visible && service.authKind !== "account" && !!provider;
    const change: Target = {
      mode: "service",
      serviceId: service.id,
      profileId: members[0]?.id,
    };
    const add: Target = { mode: "model", serviceId: service.id };
    return (
      <ServiceRow
        key={service.id}
        title={serviceLabel(service)}
        service={service}
        status={
          <>
            <span className="model-badge">{authLabel[service.authKind]}</span>
            {!service.visible && <span className="model-badge">已隐藏</span>}
          </>
        }
        actions={
          editable ? (
            <>
              <button
                type="button"
                className={serviceConfigured(service) ? "plain" : "secondary"}
                aria-expanded={isTarget(change)}
                disabled={busy}
                onClick={(e) => start(change, e.currentTarget)}
              >
                {serviceConfigured(service) ? "编辑" : "配置连接"}
              </button>
              {members.length > 0 && (
                <button
                  type="button"
                  className="plain"
                  aria-expanded={isTarget(add)}
                  disabled={busy}
                  onClick={(e) => start(add, e.currentTarget)}
                >
                  添加模型
                </button>
              )}
            </>
          ) : (
            <span className="model-badge">只读</span>
          )
        }
      >
        <p className="model-service-note">
          {credentialLabel[service.credentialStatus ?? "unknown"]}
          {service.baseUrl && (
            <>
              <span aria-hidden="true">·</span>
              <span>{service.baseUrl}</span>
            </>
          )}
          {editable && !service.baseUrl && " · 旧地址需重新填写"}
        </p>
        {isTarget(change) && (
          <div className="model-service-detail">{editor(change)}</div>
        )}
        {isTarget(add) && (
          <div className="model-service-detail">{editor(add)}</div>
        )}
      </ServiceRow>
    );
  };

  const sections = [
    { id: "models", label: "模型" },
    { id: "services", label: "服务" },
  ] as const;
  let contents: ReactNode;
  if (!snapshot) {
    contents = (
      <section className="model-card">
        <p role="status">
          {busy ? "正在读取模型与接入…" : "暂时无法读取模型配置。"}
        </p>
        {!busy && (
          <button type="button" className="plain" onClick={() => void reload()}>
            重新读取
          </button>
        )}
      </section>
    );
  } else if (snapshot.status === "invalid" && !target) {
    contents = (
      <section className="model-card">
        <h3>当前配置无法读取</h3>
        <p className="model-error" role="alert">
          无法安全使用当前配置，不会用空白文件覆盖它。
        </p>
        <div className="model-actions">
          <button
            type="button"
            className="plain"
            disabled={busy}
            onClick={() => void reload()}
          >
            重新读取
          </button>
          {snapshot.canRestore && (
            <button
              type="button"
              className="secondary"
              data-testid="model-setup-restore"
              disabled={busy}
              onClick={restore}
            >
              恢复最近有效配置
            </button>
          )}
        </div>
      </section>
    );
  } else {
    const configured = snapshot.services.filter(serviceConfigured);
    const incomplete = snapshot.services.filter(
      (service) => !serviceConfigured(service),
    );
    const known = snapshot.providers.filter(
      (provider) =>
        provider.backend !== "custom" &&
        !snapshot.services.some(
          (record) => record.backend === provider.backend && record.visible,
        ),
    );
    const custom: Target = { mode: "create", backend: "custom" };
    contents = (
      <>
        <div className="model-controls">
          <div
            className="model-section-switcher"
            role="group"
            aria-label="模型与服务分类"
          >
            {sections.map((item) => (
              <button
                type="button"
                key={item.id}
                aria-pressed={category === item.id}
                onClick={() => setCategory(item.id)}
              >
                {item.label}
              </button>
            ))}
          </div>
          {!customDialog && <Feedback notice={notice} />}
        </div>
        <section
          className="model-visibility"
          aria-label="模型"
          hidden={category !== "models"}
        >
          {profiles.length > 0 && (
            <section className="model-card model-default-card">
              <div className="model-default-controls">
                <label className="model-field">
                  默认模型
                  <select
                    data-testid="settings-default-model"
                    disabled={busy || !canManage}
                    value={mainProfile?.id ?? ""}
                    onChange={(e) => updateProfile(e.target.value)}
                  >
                    {!mainProfile && (
                      <option value="" disabled>
                        选择默认模型
                      </option>
                    )}
                    {profiles.map((profile) => (
                      <option key={profile.id} value={profile.id}>
                        {dropdownLabel(profile)}
                      </option>
                    ))}
                  </select>
                </label>
                {mainProfile && mainEfforts.length > 0 && (
                  <label className="model-field">
                    思考等级
                    <select
                      data-testid="settings-reasoning"
                      disabled={busy || !canManage}
                      value={mainEfforts.includes(mainEffort) ? mainEffort : ""}
                      onChange={(e) => updateReasoning(e.target.value)}
                    >
                      {!mainEfforts.includes(mainEffort) && (
                        <option value="" disabled>
                          {mainEffort ? reasoningLabel(mainEffort) : "不确定"}
                        </option>
                      )}
                      {mainEfforts.map((value) => (
                        <option key={value} value={value}>
                          {reasoningLabel(value)}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
              </div>
              <p className="model-help">
                {mainProfile?.credentialStatus === "env_missing"
                  ? "此配置缺少环境凭据。设为默认不会补上凭据，可在「服务」里修复。"
                  : "共享默认用于新对话，不替换已经连接的会话。"}
              </p>
            </section>
          )}
          <input
            type="search"
            className="model-visibility-search"
            aria-label="搜索模型"
            placeholder="搜索模型…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          {groups.map(({ service, serviceName, members }) => (
            <ModelVisibilityGroup
              key={service.id}
              serviceName={serviceName}
              profiles={members}
              searchKey={words.join(" ")}
            >
              {(profile) => {
                const change: Target = {
                  mode: "model",
                  serviceId: service.id,
                  profileId: profile.id,
                };
                const editable =
                  service.authKind !== "account" &&
                  snapshot.providers.some(
                    (row) => row.backend === service.backend,
                  );
                const name = profile.displayName || profile.model;
                return (
                  <li
                    key={profile.id}
                    data-testid="model-setup-row"
                    data-profile={profile.id}
                  >
                    <div className="model-profile-line">
                      <div className="model-profile-label">
                        <span title={profile.model}>{name}</span>
                        {profile.id === snapshot.defaultProfile && (
                          <span className="model-badge">默认</span>
                        )}
                      </div>
                      {editable && (
                        <div className="model-service-actions">
                          <button
                            type="button"
                            className="plain"
                            aria-expanded={isTarget(change)}
                            disabled={busy}
                            onClick={(e) => start(change, e.currentTarget)}
                          >
                            编辑
                          </button>
                          {service.probeAvailable &&
                            serviceConfigured(service) && (
                              <button
                                type="button"
                                className="plain"
                                disabled={busy}
                                onClick={() => probe(profile.id)}
                              >
                                测试
                              </button>
                            )}
                        </div>
                      )}
                    </div>
                    {isTarget(change) && (
                      <div className="model-service-detail">
                        {editor(change)}
                      </div>
                    )}
                  </li>
                );
              }}
            </ModelVisibilityGroup>
          ))}
          {!groups.length && (
            <p className="model-visibility-empty" role="status">
              {words.length
                ? "没有匹配的模型。"
                : "连接服务后，可用模型会显示在这里。"}
            </p>
          )}
          {profiles.length === 0 && (
            <div className="model-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => setCategory("services")}
                data-testid="model-open-services"
              >
                前往服务
              </button>
            </div>
          )}
        </section>
        <section
          className="model-services"
          aria-label="服务"
          hidden={category !== "services"}
        >
          <div className="model-service-list">
            <h3>已配置</h3>
            {configured.map(renderService)}
            {configured.length === 0 && (
              <p className="model-service-empty">还没有已配置的服务。</p>
            )}
            <div className="model-service-group-heading">
              <h3>可连接</h3>
              <button
                type="button"
                className="secondary"
                aria-haspopup="dialog"
                data-testid="model-management-add"
                disabled={busy || !canManage}
                onClick={(e) => start(custom, e.currentTarget)}
              >
                添加自定义服务
              </button>
            </div>
            {incomplete.map(renderService)}
            {known.map((provider) => {
              const add: Target = { mode: "create", backend: provider.backend };
              return (
                <ServiceRow
                  key={provider.backend}
                  title={provider.label.replace(/ SDK$/, "")}
                  provider={provider}
                  status={<span className="model-badge">API Key</span>}
                  actions={
                    <button
                      type="button"
                      className="secondary"
                      aria-expanded={isTarget(add)}
                      disabled={busy || !canManage}
                      onClick={(e) => start(add, e.currentTarget)}
                    >
                      连接
                    </button>
                  }
                >
                  {isTarget(add) && (
                    <div className="model-service-detail">{editor(add)}</div>
                  )}
                </ServiceRow>
              );
            })}
          </div>
          {customDialog && (
            <CustomServiceDialog busy={busy} close={() => stopEditing()}>
              {editor(custom, true)}
            </CustomServiceDialog>
          )}
        </section>
      </>
    );
  }
  const body = (
    <div
      ref={root}
      className="model-management model-settings-stack"
      data-testid="model-management"
      aria-busy={busy || undefined}
    >
      {!embedded && fromSettings && !target && (
        <button
          type="button"
          className="plain model-back"
          disabled={busy}
          onClick={close}
        >
          ‹ 返回设置
        </button>
      )}
      {(!snapshot || (snapshot.status === "invalid" && !target)) && (
        <Feedback notice={notice} />
      )}
      {contents}
    </div>
  );
  if (embedded) return body;
  return (
    <Dialog
      label="模型与接入"
      size="wide"
      description="模型和凭据来源与此电脑的 CBA 终端共用。"
      close={leave}
    >
      {body}
    </Dialog>
  );
}
