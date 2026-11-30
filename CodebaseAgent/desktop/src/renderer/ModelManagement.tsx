import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import type { ModelSetup, ModelSetupDraft } from "../shared";
import { Dialog, Icon } from "./parts";
import { reasoningLabel } from "./composer-reasoning";
import "./model-management.css";

type Snapshot = ModelSetup;
type Profile = Snapshot["profiles"][number];
type Protocol = ModelSetupDraft["protocol"];
type Auth = ModelSetupDraft["auth"]["kind"];
type Mode = "create" | "service" | "model";
type Target = { mode: Mode; serviceId?: string; profileId?: string };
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
    s.providers.find((row) => row.backend === service?.backend) ??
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
}) {
  const [fields, set] = useState(() => initialFields(snapshot, target));
  const [version, setVersion] = useState(snapshot.version);
  const [conflict, setConflict] = useState(false);
  const [retired, setRetired] = useState(false);
  const [formError, setFormError] = useState("");
  const touched = useRef(new Set<keyof Fields>());
  const first = useRef<HTMLFormElement>(null);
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
      ?.querySelector<HTMLElement>("input:not(:disabled),select:not(:disabled)")
      ?.focus({ preventScroll: true });
  }, []);
  function update<K extends keyof Fields>(key: K, value: Fields[K]) {
    setFormError("");
    touched.current.add(key);
    set((previous) => ({ ...previous, [key]: value }));
  }
  function backend(value: string) {
    const choice = snapshot.providers.find((p) => p.backend === value);
    if (!choice) return;
    update("backend", value);
    update("protocol", choice.protocols[0] as Protocol);
    update("auth", value === "custom" ? "none" : "environment");
    update("variable", "");
    update("baseUrl", "");
    update("reasoningDialect", "");
    update("reasoningLevels", []);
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
      displayName: fields.displayName.trim() || undefined,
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
  return (
    <form
      className="model-editor"
      ref={first}
      onSubmit={(e) => void submit(e)}
      data-testid="model-setup-form"
    >
      <header>
        <h3>
          {target.mode === "create"
            ? "添加接入与首个模型"
            : target.mode === "service"
              ? "编辑接入"
              : existingModel
                ? "编辑模型"
                : "添加模型"}
        </h3>
        <p>
          {target.mode === "create"
            ? "先确定接入和认证，再填写一个可实际请求的模型。"
            : target.mode === "service"
              ? "同一接入的模型共享 API 地址与凭据。"
              : "保存后，其他会话选择与正在执行的轮次不受影响。"}
        </p>
      </header>
      <fieldset disabled={busy || retired}>
        {editsService && (
          <>
            {target.mode === "create" && (
              <label className="model-field">
                接入类型
                <select
                  data-testid="model-setup-backend"
                  value={fields.backend}
                  onChange={(e) => backend(e.target.value)}
                >
                  {snapshot.providers.map((p) => (
                    <option key={p.backend} value={p.backend}>
                      {p.label}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <label className="model-field">
              接入名称 <small>可选</small>
              <input
                data-testid="model-setup-service-name"
                value={fields.serviceName}
                onChange={(e) => update("serviceName", e.target.value)}
                maxLength={160}
                placeholder={loadedProvider?.label || "例如：本地模型"}
              />
            </label>
            <label className="model-field">
              API 地址{" "}
              {target.mode === "create" && fields.backend !== "custom" && (
                <small>留空用官方默认</small>
              )}
              <input
                data-testid="model-setup-endpoint"
                required={
                  fields.backend === "custom" && target.mode === "create"
                }
                type="url"
                autoComplete="off"
                spellCheck={false}
                value={fields.baseUrl}
                placeholder={loadedProvider?.baseUrl || "https://…/v1"}
                onChange={(e) => update("baseUrl", e.target.value)}
                maxLength={1024}
              />
            </label>
            <label className="model-field">
              凭据来源
              <select
                data-testid="model-setup-auth"
                value={fields.auth}
                onChange={(e) => update("auth", e.target.value as Auth)}
              >
                {service && <option value="keep">保留现有凭据设置</option>}
                <option value="environment">绑定进程环境变量</option>
                {snapshot.protectedStorage && (
                  <option value="protected">保存到系统凭据存储</option>
                )}
                {fields.backend === "custom" && (
                  <option value="none">无需凭据</option>
                )}
              </select>
            </label>
            {fields.auth === "environment" && (
              <>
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
                </label>
                <p className="model-help">
                  只填变量名，不填密钥。变量应在桌面和终端启动时所在的环境中可见。
                </p>
              </>
            )}
            {fields.auth === "protected" && snapshot.protectedStorage && (
              <p className="model-help">
                点击保存后，在独立窗口填写 API
                密钥；主界面不会接收它。存储不可用时，CBA 不会解锁或改用明文。
              </p>
            )}
          </>
        )}
        {target.mode === "service" && existingModel && (
          <p className="model-help">
            会保留此接入的模型配置。其他受影响的模型可在确认窗口核对。
          </p>
        )}
        {(target.mode !== "service" || !existingModel) && (
          <>
            <div className="model-fields-pair">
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
                  placeholder="填服务端的模型或部署 ID"
                />
              </label>
              <label className="model-field">
                显示名称 <small>可选</small>
                <input
                  data-testid="model-setup-display-name"
                  value={fields.displayName}
                  maxLength={160}
                  onChange={(e) => update("displayName", e.target.value)}
                  placeholder="用于模型选择列表"
                />
              </label>
            </div>
            <label className="model-field">
              请求协议
              <select
                data-testid="model-setup-protocol"
                value={fields.protocol}
                onChange={(e) => protocol(e.target.value as Protocol)}
              >
                {(loadedProvider?.protocols ?? []).map((p) => (
                  <option key={p} value={p}>
                    {protocolLabel[p as Protocol]}
                  </option>
                ))}
              </select>
            </label>
            <details className="model-setup-advanced">
              <summary>容量设置</summary>
              <p className="model-help">
                新模型留空采用 CBA
                的设置，不表示服务商容量。编辑时，没改动的值保持原样。
              </p>
              <div className="model-fields-pair">
                <label className="model-field">
                  上下文窗口 <small>token</small>
                  <input
                    type="number"
                    min={2}
                    step={1}
                    inputMode="numeric"
                    value={fields.contextWindowTokens}
                    onChange={(e) =>
                      update("contextWindowTokens", e.target.value)
                    }
                  />
                </label>
                <label className="model-field">
                  最大输出 <small>token</small>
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
            </details>
            <label className="model-default-check">
              <input
                data-testid="model-setup-make-default"
                type="checkbox"
                checked={fields.makeDefault}
                onChange={(e) => update("makeDefault", e.target.checked)}
                disabled={!snapshot.profiles.length}
              />
              {!snapshot.profiles.length
                ? "首个模型将设为共享默认"
                : "设为共享默认模型"}
            </label>
          </>
        )}
        {(customResponses || customChat) && (
          <details
            className="model-setup-advanced"
            data-testid="model-setup-reasoning"
          >
            <summary>声明已支持的思考等级</summary>
            <p className="model-help">
              只声明服务实际支持的选项；不会发请求验证，也不会更改正在执行的轮。
              {customChat && "Chat 推理格式属于接入，会影响同接入的模型。"}
            </p>
            {customChat && (
              <label className="model-field">
                Chat 推理格式
                <select
                  value={fields.reasoningDialect}
                  onChange={(event) => {
                    update("reasoningDialect", event.target.value);
                    update("reasoningLevels", []);
                  }}
                >
                  <option value="">不声明</option>
                  {Object.entries(chatReasoning).map(([key, choice]) => (
                    <option key={key} value={key}>
                      {choice.label}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {offeredLevels.length ? (
              <div className="model-fields-pair" aria-label="支持的等级">
                {offeredLevels.map((level) => (
                  <label className="model-default-check" key={level}>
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
              </div>
            ) : customChat && fields.reasoningDialect === "mimo" ? (
              <p className="model-help">此格式只有开关，不支持数值档位。</p>
            ) : null}
          </details>
        )}
      </fieldset>
      {formError && (
        <p className="model-help" role="status">
          {formError}
        </p>
      )}
      {conflict && !retired && (
        <button
          type="button"
          className="model-secondary"
          disabled={busy}
          onClick={() => void rebase()}
        >
          读取最新配置并保留修改
        </button>
      )}
      <footer className="model-actions">
        <button
          type="button"
          className="model-secondary"
          disabled={busy}
          onClick={cancel}
        >
          取消
        </button>
        <button
          type="submit"
          className="primary"
          data-testid="model-setup-save"
          disabled={busy || conflict || retired}
        >
          {busy ? "正在处理…" : "保存配置"}
        </button>
      </footer>
    </form>
  );
}

export function ModelManagement({
  projectId,
  fromSettings,
  close,
  accepted,
}: {
  projectId?: string;
  fromSettings: boolean;
  close: () => void;
  accepted: (state: Snapshot) => void;
}) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [category, setCategory] = useState<"models" | "services">("models");
  const [target, setTarget] = useState<Target>();
  const [filter, setFilter] = useState("");
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState(true);
  const alive = useRef(true);
  const active = useRef(false);
  const origin = useRef<HTMLElement>(null);
  const formOpen = !!target;
  const display = (state: Snapshot) => {
    setSnapshot(state);
    accepted(state);
  };
  const update = async <T,>(
    action: () => Promise<T>,
    apply: (result: T) => void,
  ) => {
    if (active.current) return;
    active.current = true;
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
      if (alive.current) setBusy(false);
    }
  };
  const reload = async () => {
    const result = await update(
      () => window.cba.modelSettings(projectId),
      display,
    );
    return result?.result;
  };
  useEffect(() => {
    alive.current = true;
    void reload();
    return () => {
      alive.current = false;
    };
    // Scoped to the mounted settings surface; no watcher or background calls.
  }, [projectId]);
  const start = (value: Target, element: HTMLElement) => {
    origin.current = element;
    setNotice(undefined);
    setTarget(value);
  };
  const stopEditing = (afterSave = false) => {
    setTarget(undefined);
    if (!afterSave) setNotice(undefined);
    requestAnimationFrame(() => {
      const el = origin.current;
      if (el?.isConnected) el.focus({ preventScroll: true });
      else
        document
          .querySelector<HTMLElement>("[data-testid=model-management-add]")
          ?.focus({ preventScroll: true });
    });
  };
  const leave = () => {
    if (active.current) return;
    if (formOpen) stopEditing();
    else close();
  };
  const save = async (version: string, draft: ModelSetupDraft) => {
    const result = await update(
      () => window.cba.saveModelSetup(projectId, version, draft),
      (state) => {
        display(state);
        setNotice({
          kind: "info",
          text: "已保存模型设置。回到对话后可自行发送草稿。",
        });
        setCategory("models");
        setFilter("");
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
  const shown = profiles.filter((p) => {
    const query = filter.trim().toLocaleLowerCase();
    return (
      !query ||
      [p.displayName, p.model, serviceFor(p)?.displayName, p.id].some((value) =>
        value?.toLocaleLowerCase().includes(query),
      )
    );
  });
  const updateProfile = (id: string) => {
    if (!canManage) return;
    void update(
      async () => {
        await window.cba.setProfile(projectId, id, snapshot.version);
        return window.cba.modelSettings(projectId);
      },
      (state) => {
        display(state);
        setNotice({
          kind: "info",
          text: "已更新共享默认模型。不会替换已连接会话。",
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
  const add = (element: HTMLElement) => start({ mode: "create" }, element);
  let contents: ReactNode;
  if (!snapshot) {
    contents = (
      <div className="model-empty" role="status">
        {busy ? "正在读取本机配置…" : "暂时无法读取本机配置。"}
        {!busy && (
          <button
            type="button"
            className="model-secondary"
            onClick={() => void reload()}
          >
            重新读取
          </button>
        )}
      </div>
    );
  } else if (snapshot.status === "invalid" && !formOpen) {
    contents = (
      <section className="model-empty">
        <h3>当前配置无法读取</h3>
        <p>无法安全使用当前配置，不会用空白文件覆盖它。</p>
        <div className="model-actions">
          <button
            type="button"
            className="model-secondary"
            disabled={busy}
            onClick={() => void reload()}
          >
            重新读取
          </button>
          {snapshot.canRestore && (
            <button
              type="button"
              className="primary"
              disabled={busy}
              data-testid="model-setup-restore"
              onClick={restore}
            >
              恢复最近有效配置
            </button>
          )}
        </div>
      </section>
    );
  } else if (target) {
    contents = (
      <ModelEditor
        target={target}
        snapshot={snapshot}
        busy={busy}
        save={save}
        reload={reload}
        cancel={() => stopEditing()}
      />
    );
  } else if (!profiles.length && !snapshot.services.length) {
    contents = (
      <section className="model-empty">
        <h3>配置首个模型</h3>
        <p>
          添加服务和模型后，就能在 CBA
          的桌面和终端中使用。这一步不会发送对话或测试请求。
        </p>
        <button
          type="button"
          className="primary"
          data-testid="model-management-add"
          disabled={busy}
          onClick={(e) => add(e.currentTarget)}
        >
          <Icon n="plus" size={15} /> 添加接入
        </button>
      </section>
    );
  } else {
    contents = (
      <>
        <div className="model-management-bar">
          <div className="model-switch" role="group" aria-label="模型设置分类">
            <button
              type="button"
              aria-pressed={category === "models"}
              onClick={() => setCategory("models")}
            >
              模型
            </button>
            <button
              type="button"
              aria-pressed={category === "services"}
              onClick={() => setCategory("services")}
            >
              接入
            </button>
          </div>
          <button
            type="button"
            className="model-secondary"
            data-testid="model-management-add"
            disabled={busy}
            onClick={(e) => add(e.currentTarget)}
          >
            <Icon n="plus" size={15} /> 添加接入
          </button>
        </div>
        {category === "models" ? (
          <section className="model-list" aria-label="已配置模型">
            <input
              className="model-search"
              type="search"
              aria-label="搜索已配置模型"
              placeholder="搜索名称、模型 ID 或接入…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
            {!shown.length && (
              <p className="model-help">
                {filter
                  ? "没有匹配的模型。"
                  : "还没有模型。请在接入页添加一个模型。"}
              </p>
            )}
            <ul>
              {shown.map((profile) => {
                const service = serviceFor(profile);
                const named = profile.displayName || profile.model;
                const isDefault = profile.id === snapshot.defaultProfile;
                const editable =
                  service &&
                  service.authKind !== "account" &&
                  snapshot.providers.some(
                    (row) => row.backend === service.backend,
                  );
                const canProbe =
                  editable &&
                  service.probeAvailable &&
                  (service.credentialStatus === "not_required" ||
                    service.credentialStatus === "unverified" ||
                    service.credentialStatus === "protected_configured");
                return (
                  <li
                    className="model-management-row"
                    key={profile.id}
                    data-testid="model-setup-row"
                    data-profile={profile.id}
                  >
                    <div className="model-management-label">
                      <strong title={named}>{named}</strong>
                      {isDefault && <span className="model-tag">默认</span>}
                      <p>
                        {service?.displayName || service?.id || "接入未知"} ·{" "}
                        {profile.model}
                      </p>
                    </div>
                    <div className="model-row-actions">
                      {!isDefault && service?.visible !== false && (
                        <button
                          type="button"
                          className="model-secondary"
                          disabled={busy}
                          onClick={() => updateProfile(profile.id)}
                        >
                          设为默认
                        </button>
                      )}
                      {editable && (
                        <button
                          type="button"
                          className="model-secondary"
                          disabled={busy}
                          onClick={(e) =>
                            start(
                              {
                                mode: "model",
                                serviceId: profile.service,
                                profileId: profile.id,
                              },
                              e.currentTarget,
                            )
                          }
                        >
                          编辑
                        </button>
                      )}
                      {canProbe && (
                        <button
                          type="button"
                          className="model-secondary"
                          disabled={busy}
                          onClick={() => probe(profile.id)}
                        >
                          测试
                        </button>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
            <p className="model-help">
              测试需确认目的地址，会向服务发送一次小请求；不会创建对话。
            </p>
          </section>
        ) : (
          <section className="model-list" aria-label="已配置接入">
            <ul>
              {snapshot.services.map((service) => {
                const members = profiles.filter(
                  (p) => p.service === service.id,
                );
                const provider = snapshot.providers.find(
                  (row) => row.backend === service.backend,
                );
                const editable = service.authKind !== "account" && !!provider;
                return (
                  <li
                    className="model-management-row"
                    key={service.id}
                    data-testid="model-service-row"
                    data-service={service.id}
                  >
                    <div className="model-management-label">
                      <strong>
                        {service.displayName || provider?.label || service.id}
                      </strong>
                      <p>
                        {credentialLabel[
                          service.credentialStatus ?? "unknown"
                        ] || "凭据待确认"}{" "}
                        · {members.length} 个模型
                        {!service.visible ? " · 已隐藏" : ""}
                        {editable && !service.baseUrl
                          ? " · 旧地址需重新填写"
                          : ""}
                      </p>
                    </div>
                    {editable ? (
                      <div className="model-row-actions">
                        <button
                          type="button"
                          className="model-secondary"
                          disabled={busy}
                          onClick={(e) =>
                            start(
                              {
                                mode: "service",
                                serviceId: service.id,
                                profileId: members[0]?.id,
                              },
                              e.currentTarget,
                            )
                          }
                        >
                          {members.length ? "编辑接入" : "配置接入与模型"}
                        </button>
                        {members.length > 0 && (
                          <button
                            type="button"
                            className="model-secondary"
                            disabled={busy}
                            onClick={(e) =>
                              start(
                                { mode: "model", serviceId: service.id },
                                e.currentTarget,
                              )
                            }
                          >
                            添加模型
                          </button>
                        )}
                      </div>
                    ) : (
                      <span className="model-help">此接入在桌面只读</span>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>
        )}
      </>
    );
  }
  return (
    <Dialog
      label="模型与接入"
      size="wide"
      description="模型、默认值和凭据来源与此电脑的 CBA 终端共用。"
      close={leave}
    >
      <div
        className="model-management"
        data-testid="model-management"
        aria-busy={busy || undefined}
      >
        {fromSettings && !formOpen && (
          <button
            type="button"
            className="model-back model-secondary"
            disabled={busy}
            onClick={close}
          >
            ‹ 返回设置
          </button>
        )}
        {notice && (
          <p
            data-testid="model-setup-notice"
            className={"model-notice " + notice.kind}
            role={notice.kind === "error" ? "alert" : "status"}
          >
            {notice.text}
          </p>
        )}
        {contents}
      </div>
    </Dialog>
  );
}
