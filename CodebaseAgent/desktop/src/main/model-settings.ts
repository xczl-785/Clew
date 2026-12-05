import type {
  ModelProbe,
  ModelSetup,
  ModelSetupDraft,
  ModelServiceDraft,
  ModelKeyTarget,
  KeyFieldBounds,
  KeyFieldState,
  SavedModelSetup,
} from "../shared.ts";

type RecordValue = Record<string, unknown>;
type Query = (
  body: RecordValue,
  options?: { timeoutMs?: number; immediate?: boolean },
) => Promise<unknown>;
type Confirm = (message: string, detail: string) => Promise<void>;
const controls = /[\p{Cc}\p{Cf}]/u;
const textKeys = {
  profileId: 512,
  serviceId: 512,
  backend: 80,
  baseUrl: 2048,
  serviceName: 240,
  model: 512,
  displayName: 240,
  reasoningDialect: 80,
} as const;

function object(value: unknown): value is RecordValue {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function modelSetupText(value: unknown, limit: number): string {
  if (
    typeof value !== "string" ||
    !value.trim() ||
    value.length > limit ||
    controls.test(value)
  ) {
    throw Error("invalid_model_setup");
  }
  return value;
}

function noExtra(args: unknown[]) {
  if (args.length) throw Error("invalid_model_setup");
}

export function validateModelSetupDraft(raw: unknown): ModelSetupDraft {
  if (!object(raw) || !object(raw.auth)) throw Error("invalid_model_setup");
  const result: RecordValue = {};
  for (const [key, value] of Object.entries(raw)) {
    if (value === undefined) continue;
    if (Object.hasOwn(textKeys, key)) {
      result[key] = modelSetupText(
        value,
        textKeys[key as keyof typeof textKeys],
      );
      continue;
    }
    switch (key) {
      case "protocol":
        if (
          value !== "chat_completions" &&
          value !== "responses" &&
          value !== "gemini_generate_content"
        )
          throw Error("invalid_model_setup");
        result.protocol = value;
        break;
      case "vertex":
        if (
          !object(value) ||
          Object.keys(value).some(
            (key) => key !== "project" && key !== "location",
          )
        )
          throw Error("invalid_model_setup");
        result.vertex = {
          project: modelSetupText(value.project, 128),
          location: modelSetupText(value.location, 128),
        };
        break;
      case "contextWindowTokens":
      case "maxOutputTokens":
        if (
          typeof value !== "number" ||
          !Number.isSafeInteger(value) ||
          value <= 0
        )
          throw Error("invalid_model_setup");
        result[key] = value;
        break;
      case "reasoningLevels":
        if (!Array.isArray(value) || value.length > 32)
          throw Error("invalid_model_setup");
        result[key] = value.map((level) => modelSetupText(level, 80));
        break;
      case "makeDefault":
        if (typeof value !== "boolean") throw Error("invalid_model_setup");
        result.makeDefault = value;
        break;
      case "auth":
        break;
      default:
        throw Error("invalid_model_setup");
    }
  }
  if (!result.model || !result.protocol) throw Error("invalid_model_setup");
  const auth = raw.auth;
  if (auth.kind === "environment") {
    if (Object.keys(auth).some((key) => key !== "kind" && key !== "variable"))
      throw Error("invalid_model_setup");
    const variable = modelSetupText(auth.variable, 128);
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(variable))
      throw Error("invalid_model_setup");
    result.auth = { kind: auth.kind, variable };
  } else {
    if (
      Object.keys(auth).length !== 1 ||
      (auth.kind !== "none" &&
        auth.kind !== "keep" &&
        auth.kind !== "protected" &&
        auth.kind !== "google_adc")
    )
      throw Error("invalid_model_setup");
    result.auth = { kind: auth.kind };
  }
  return result as ModelSetupDraft;
}

export function checkedModelEndpoint(raw: unknown): URL {
  if (
    typeof raw !== "string" ||
    raw.length > 2048 ||
    /[?#]/.test(raw) ||
    controls.test(raw)
  ) {
    throw Error("probe_destination");
  }
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw Error("probe_destination");
  }
  if (
    !url.hostname ||
    url.username ||
    url.password ||
    (url.protocol !== "https:" &&
      (url.protocol !== "http:" ||
        !["127.0.0.1", "[::1]"].includes(url.hostname)))
  ) {
    throw Error("probe_destination");
  }
  return url;
}

/** The ordinary renderer can select a destination, never hold a secret. */
export interface InlineProtectedInput {
  mount(
    scope: string,
    fieldId: string,
    bounds: KeyFieldBounds,
  ): Promise<KeyFieldState>;
  position(
    fieldId: string,
    bounds: KeyFieldBounds | null,
    sequence: number,
  ): void;
  clear(fieldId: string): void;
  unmount(fieldId: string): void;
  status(fieldId: string): KeyFieldState;
  focus(fieldId: string): void;
  theme(fieldId: string, theme: "light" | "dark" | "system"): void;
  consume(scope: string): Promise<string>;
  complete(scope: string, saved: boolean): void;
}

export function validateModelKeyTarget(raw: unknown): ModelKeyTarget {
  if (!object(raw)) throw Error("invalid_model_setup");
  const result: RecordValue = {};
  for (const [key, value] of Object.entries(raw)) {
    if (value === undefined) continue;
    if (key !== "serviceId" && key !== "backend" && key !== "baseUrl")
      throw Error("invalid_model_setup");
    result[key] = modelSetupText(value, textKeys[key]);
  }
  return result as ModelKeyTarget;
}

export function validateModelServiceDraft(raw: unknown): ModelServiceDraft {
  if (!object(raw)) throw Error("invalid_model_setup");
  const allowed = new Set([
    "serviceId",
    "backend",
    "baseUrl",
    "serviceName",
    "vertex",
    "auth",
    "reasoningDialect",
    "reasoningLevels",
  ]);
  if (Object.keys(raw).some((key) => !allowed.has(key)))
    throw Error("invalid_model_setup");
  const {
    model: _model,
    protocol: _protocol,
    ...draft
  } = validateModelSetupDraft({
    ...raw,
    model: "service-only-validation",
    protocol: "responses",
  });
  if (draft.auth.kind === "environment") throw Error("invalid_model_setup");
  return draft;
}

function serviceScope(
  repo: string | undefined,
  setup: ModelSetup,
  target: ModelKeyTarget,
): string {
  const previous = setup.services.find(
    (service) => service.id === target.serviceId,
  );
  if (target.serviceId && !previous) throw Error("invalid_model_setup");
  const backend = target.backend ?? previous?.backend ?? "custom";
  const provider = setup.providers.find((entry) => entry.backend === backend);
  if (!provider || backend === "chatgpt_siwc")
    throw Error("invalid_model_setup");
  const endpoint = checkedModelEndpoint(
    target.baseUrl ??
      (previous?.backend === backend ? previous.baseUrl : provider.baseUrl),
  );
  if (backend === "google_vertex" || previous?.backend === "google_vertex") {
    // Vertex is a fixed provider, not a renderer-supplied credential destination.
    if (
      (previous && backend !== previous.backend) ||
      endpoint.href !== checkedModelEndpoint(provider.baseUrl).href
    )
      throw Error("credential_scope_changed");
  }
  return JSON.stringify([
    repo ?? null,
    setup.version,
    target.serviceId ?? null,
    backend,
    endpoint.href.replace(/\/+$/, ""),
  ]);
}

export function protectedKeyScope(
  repo: string | undefined,
  setup: ModelSetup,
  target: ModelKeyTarget,
): string {
  if (
    setup.services.find((service) => service.id === target.serviceId)
      ?.authKind === "google_adc"
  )
    throw Error("invalid_model_setup");
  return serviceScope(repo, setup, target);
}

function validateVertexAuth(
  setup: ModelSetup,
  draft: ModelServiceDraft | ModelSetupDraft,
) {
  const previous = setup.services.find(
    (service) => service.id === draft.serviceId,
  );
  if ((draft.backend ?? previous?.backend) !== "google_vertex") return;
  const auth =
    draft.auth.kind === "keep" ? previous?.authKind : draft.auth.kind;
  if (
    (previous &&
      (auth === "google_adc") !== (previous.authKind === "google_adc")) ||
    (auth !== "google_adc" && draft.vertex)
  )
    throw Error("invalid_model_setup");
}

function keyTarget(draft: ModelKeyTarget): ModelKeyTarget {
  return {
    serviceId: draft.serviceId,
    backend: draft.backend,
    baseUrl: draft.baseUrl,
  };
}

export function checkedSetup(raw: unknown): ModelSetup {
  if (
    !object(raw) ||
    typeof raw.version !== "string" ||
    !Array.isArray(raw.services) ||
    !Array.isArray(raw.profiles) ||
    !Array.isArray(raw.providers) ||
    (raw.status !== "empty" &&
      raw.status !== "configured" &&
      raw.status !== "invalid")
  ) {
    throw Error("invalid_data_reply");
  }
  // Do not forward arbitrary additional keys even from the bundled sidecar.
  // Its configuration projection is already secret-free, not a provider body.
  const details = (row: RecordValue, keys: string[]) =>
    Object.fromEntries(keys.map((key) => [key, row[key]]));
  const rows = (list: unknown[], keys: string[]) =>
    list.filter(object).map((row) => details(row, keys));
  const profiles = raw.profiles.filter(object).map((row) => ({
    ...details(row, [
      "id",
      "model",
      "displayName",
      "service",
      "serviceLabel",
      "backend",
      "credentialStatus",
      "reasoningLevels",
      "reasoningSource",
      "protocol",
      "contextMode",
      "compactThresholdMode",
      "contextWindowTokens",
      "maxOutputTokens",
      "visible",
    ]),
    reasoning: object(row.reasoning)
      ? details(row.reasoning, ["mode", "effort"])
      : typeof row.reasoning === "string"
        ? row.reasoning
        : undefined,
    reasoningChoices: Array.isArray(row.reasoningChoices)
      ? rows(row.reasoningChoices, ["value", "mode", "effort"])
      : undefined,
  }));
  return {
    ...details(raw, [
      "version",
      "status",
      "canRestore",
      "protectedStorage",
      "defaultProfile",
      "permission",
      "diagnostic",
    ]),
    profiles,
    services: raw.services.filter(object).map((service) => ({
      ...details(service, [
        "id",
        "backend",
        "displayName",
        "label",
        "baseUrl",
        "authKind",
        "probeAvailable",
        "credentialStatus",
        "visible",
        "reasoningDialect",
        "reasoningLevels",
        "connected",
        "catalogError",
        "catalogErrorCode",
        "catalogAt",
        "catalogLoading",
        "catalogAvailable",
        "catalogSource",
      ]),
      ...(object(service.vertex)
        ? { vertex: details(service.vertex, ["project", "location"]) }
        : {}),
      ...(Array.isArray(service.catalogModels)
        ? { catalogModels: rows(service.catalogModels, ["id", "label"]) }
        : {}),
    })),
    providers: rows(raw.providers, [
      "backend",
      "label",
      "baseUrl",
      "protocols",
      "authKind",
      "catalogAvailable",
    ]),
    ...(raw.serviceCleanupPending === true
      ? { serviceCleanupPending: true }
      : {}),
  } as ModelSetup;
}

export function createModelSetupHandlers(input: {
  resolveRepo: (projectId: unknown) => string | undefined;
  query: Query;
  confirm: Confirm;
  requestProtectedSecret: () => Promise<string>;
  protectedSupported: boolean;
  protectedInput?: () => InlineProtectedInput;
}) {
  const { resolveRepo, query, confirm, requestProtectedSecret } = input;
  const catalogNotices = new Map<
    string,
    { version: string; error: string | null; code?: string | null }
  >();
  let active = false;
  let protectedMountEpoch = 0;
  let pendingProtectedField: string | undefined;
  async function exclusive<T>(fn: () => Promise<T>): Promise<T> {
    if (active) throw Error("model_setup_busy");
    active = true;
    try {
      return await fn();
    } finally {
      active = false;
    }
  }
  async function snapshot(repo: string | undefined): Promise<ModelSetup> {
    const setup = checkedSetup(await query({ op: "modelSettings", repo }));
    for (const service of setup.services) {
      const notice = catalogNotices.get(service.id);
      if (notice?.version === setup.version) {
        service.catalogError = notice.error;
        service.catalogErrorCode = notice.code;
      }
    }
    return setup;
  }
  async function versioned(repo: string | undefined, expected: unknown) {
    const version = modelSetupText(expected, 256);
    const setup = await snapshot(repo);
    if (setup.version !== version) throw Error("version_conflict");
    return setup;
  }

  return {
    async protectedKeyMount(
      k: unknown,
      version: unknown,
      raw: unknown,
      id: unknown,
      bounds: KeyFieldBounds,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const fieldId = modelSetupText(id, 128),
        ticket = ++protectedMountEpoch;
      pendingProtectedField = fieldId;
      const repo = resolveRepo(k),
        setup = await versioned(repo, version);
      if (ticket !== protectedMountEpoch || pendingProtectedField !== fieldId)
        throw Error("credential_input_unavailable");
      if (
        !input.protectedSupported ||
        !setup.protectedStorage ||
        !input.protectedInput
      )
        throw Error("protected_credential_unsupported");
      const scope = protectedKeyScope(repo, setup, validateModelKeyTarget(raw));
      return input.protectedInput().mount(scope, fieldId, bounds);
    },
    protectedKeyPosition(
      id: unknown,
      bounds: KeyFieldBounds | null,
      sequence: number,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      input
        .protectedInput?.()
        .position(modelSetupText(id, 128), bounds, sequence);
    },
    protectedKeyClear(id: unknown, ...extra: unknown[]) {
      noExtra(extra);
      input.protectedInput?.().clear(modelSetupText(id, 128));
    },
    protectedKeyUnmount(id: unknown, ...extra: unknown[]) {
      noExtra(extra);
      const fieldId = modelSetupText(id, 128);
      if (pendingProtectedField === fieldId) {
        ++protectedMountEpoch;
        pendingProtectedField = undefined;
      }
      input.protectedInput?.().unmount(fieldId);
    },
    protectedKeyStatus(id: unknown, ...extra: unknown[]) {
      noExtra(extra);
      return (
        input.protectedInput?.().status(modelSetupText(id, 128)) ?? {
          ready: false,
          hasValue: false,
        }
      );
    },
    protectedKeyFocus(id: unknown, ...extra: unknown[]) {
      noExtra(extra);
      input.protectedInput?.().focus(modelSetupText(id, 128));
    },
    protectedKeyTheme(id: unknown, theme: unknown, ...extra: unknown[]) {
      noExtra(extra);
      if (theme !== "light" && theme !== "dark" && theme !== "system")
        throw Error("invalid_credential_theme");
      input.protectedInput?.().theme(modelSetupText(id, 128), theme);
    },
    modelSettings(k: unknown, ...extra: unknown[]) {
      noExtra(extra);
      return snapshot(resolveRepo(k));
    },
    saveModelSetup(
      k: unknown,
      version: unknown,
      raw: unknown,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const repo = resolveRepo(k);
      const draft = validateModelSetupDraft(raw);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        if (setup.status === "invalid") throw Error("settings_unavailable");
        validateVertexAuth(setup, draft);
        const previous = setup.services.find(
          (service) => service.id === draft.serviceId,
        );
        if (draft.serviceId && !previous) throw Error("invalid_model_setup");
        if (draft.auth.kind === "keep" && !previous)
          throw Error("invalid_model_setup");
        if (
          draft.auth.kind === "protected" &&
          (!input.protectedSupported || !setup.protectedStorage)
        ) {
          throw Error("protected_credential_unsupported");
        }
        const backend = draft.backend ?? previous?.backend ?? "custom";
        const provider = setup.providers.find(
          (entry) => entry.backend === backend,
        );
        // A provider switch must use that provider's selected base, not
        // silently inherit an existing destination.
        const baseUrl =
          draft.baseUrl ??
          (backend === previous?.backend
            ? previous?.baseUrl
            : provider?.baseUrl);
        if (
          backend === "google_vertex" ||
          previous?.backend === "google_vertex"
        )
          serviceScope(repo, setup, keyTarget(draft));
        const effectiveAuth =
          draft.auth.kind === "keep" ? previous!.authKind : draft.auth.kind;
        const endpoint = checkedModelEndpoint(baseUrl);
        if (
          draft.auth.kind === "keep" &&
          effectiveAuth !== "none" &&
          (backend !== previous!.backend ||
            checkedModelEndpoint(previous!.baseUrl).href.replace(/\/+$/, "") !==
              endpoint.href.replace(/\/+$/, ""))
        ) {
          throw Error("credential_scope_changed");
        }
        await confirm(
          "保存模型设置？",
          endpoint.origin +
            "\n" +
            endpoint.pathname +
            "\n这是配置绑定的模型服务。保存不会发起网络请求。" +
            (previous ? "\n同服务的其他模型也可能受到更改影响。" : ""),
        );
        let auth: RecordValue = draft.auth;
        const scope =
          draft.auth.kind === "protected"
            ? protectedKeyScope(repo, setup, keyTarget(draft))
            : "";
        let savedSuccessfully = false;
        try {
          if (draft.auth.kind === "protected")
            auth = {
              kind: "protected",
              secret: input.protectedInput
                ? await input.protectedInput().consume(scope)
                : await requestProtectedSecret(),
            };
          const response = await query(
            {
              op: "saveModelSetup",
              repo,
              version: setup.version,
              draft: { ...draft, auth, confirmShared: !!previous },
            },
            draft.auth.kind === "protected" ? { immediate: true } : undefined,
          );
          const saved = checkedSetup(response);
          const savedProfileId = (response as RecordValue).savedProfileId;
          if (
            typeof savedProfileId !== "string" ||
            !saved.profiles.some((profile) => profile.id === savedProfileId)
          )
            throw Error("invalid_data_reply");
          savedSuccessfully = true;
          return { ...saved, savedProfileId } satisfies SavedModelSetup;
        } finally {
          if (auth.kind === "protected") auth.secret = undefined;
          if (scope)
            input.protectedInput?.().complete(scope, savedSuccessfully);
        }
      });
    },
    saveModelService(
      k: unknown,
      version: unknown,
      raw: unknown,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const repo = resolveRepo(k),
        draft = validateModelServiceDraft(raw);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        if (setup.status === "invalid") throw Error("settings_unavailable");
        validateVertexAuth(setup, draft);
        const previous = setup.services.find(
          (service) => service.id === draft.serviceId,
        );
        if (
          (draft.serviceId && !previous) ||
          (draft.auth.kind === "keep" && !previous)
        )
          throw Error("invalid_model_setup");
        if (
          draft.auth.kind === "protected" &&
          (!input.protectedSupported || !setup.protectedStorage)
        )
          throw Error("protected_credential_unsupported");
        const scope =
          draft.auth.kind === "protected"
            ? protectedKeyScope(repo, setup, keyTarget(draft))
            : serviceScope(repo, setup, keyTarget(draft));
        const endpoint = JSON.parse(scope)[4] as string;
        if (
          draft.auth.kind === "keep" &&
          previous?.authKind !== "none" &&
          ((draft.backend && draft.backend !== previous?.backend) ||
            checkedModelEndpoint(previous?.baseUrl).href.replace(/\/+$/, "") !==
              endpoint)
        )
          throw Error("credential_scope_changed");
        const affected = setup.profiles.filter(
          (profile) => profile.service === previous?.id,
        );
        await confirm(
          "保存服务连接？",
          endpoint +
            "\n只保存连接，不发送网络请求。" +
            (affected.length
              ? "\n影响已有模型：" +
                affected.map((p) => p.displayName || p.model).join("、")
              : ""),
        );
        let auth: RecordValue = draft.auth,
          savedSuccessfully = false;
        try {
          if (draft.auth.kind === "protected")
            auth = {
              kind: "protected",
              secret: input.protectedInput
                ? await input.protectedInput().consume(scope)
                : await requestProtectedSecret(),
            };
          const response = await query(
            {
              op: "saveModelService",
              repo,
              version: setup.version,
              draft: { ...draft, auth, confirmShared: !!previous },
            },
            draft.auth.kind === "protected" ? { immediate: true } : undefined,
          );
          const saved = checkedSetup(response),
            savedServiceId = (response as RecordValue).savedServiceId;
          if (
            typeof savedServiceId !== "string" ||
            !saved.services.some((s) => s.id === savedServiceId)
          )
            throw Error("invalid_data_reply");
          catalogNotices.delete(savedServiceId);
          savedSuccessfully = true;
          return { ...saved, savedServiceId };
        } finally {
          if (auth.kind === "protected") auth.secret = undefined;
          if (draft.auth.kind === "protected")
            input.protectedInput?.().complete(scope, savedSuccessfully);
        }
      });
    },
    modelServiceAction(
      k: unknown,
      version: unknown,
      raw: unknown,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const repo = resolveRepo(k);
      if (
        !object(raw) ||
        Object.keys(raw).some(
          (key) => !["serviceId", "action", "visible"].includes(key),
        )
      )
        throw Error("invalid_model_setup");
      const serviceId = modelSetupText(raw.serviceId, 512),
        action = raw.action;
      if (
        ![
          "refresh",
          "disconnect",
          "visibility",
          "delete",
          "forget_disconnected_sdk",
        ].includes(action as string) ||
        (action === "visibility"
          ? typeof raw.visible !== "boolean"
          : raw.visible !== undefined)
      )
        throw Error("invalid_model_setup");
      return exclusive(async () => {
        const setup = await versioned(repo, version),
          service = setup.services.find((s) => s.id === serviceId);
        const account = service?.authKind === "account";
        if (!service || (account && action !== "disconnect"))
          throw Error("invalid_model_setup");
        if (
          action === "forget_disconnected_sdk" &&
          (service.backend === "custom" ||
            service.authKind !== "none" ||
            !setup.providers.some((p) => p.backend === service.backend))
        )
          throw Error("invalid_model_setup");
        if (action === "refresh") {
          if (service.catalogAvailable === false)
            throw Error("invalid_model_setup");
          const endpoint = checkedModelEndpoint(service.baseUrl);
          // SDK directory requests retain confirmation; a bundled public
          // directory is local data and does not use the saved Key at all.
          if (
            service.backend !== "custom" &&
            service.catalogSource !== "bundled_reference"
          )
            await confirm(
              "刷新服务的模型列表？",
              service.catalogSource === "vertex_publisher"
                ? "https://aiplatform.googleapis.com/v1beta1/publishers/google/models\n" +
                    "会使用 Google ADC 请求官方模型目录。不发送对话或项目内容。"
                : endpoint.origin +
                    "\n" +
                    endpoint.pathname +
                    "\n会使用已保存凭据请求模型目录。不发送对话或项目内容。",
            );
        } else if (
          action === "disconnect" ||
          action === "delete" ||
          action === "forget_disconnected_sdk"
        ) {
          const profiles = setup.profiles.filter(
            (p) => p.service === serviceId,
          );
          const name =
            service.label ||
            service.displayName ||
            setup.providers.find((p) => p.backend === service.backend)?.label ||
            "接入";
          await confirm(
            "断开此接入？",
            name +
              "\n" +
              `${profiles.length} 项关联模型配置将移除（含隐藏项）。` +
              (profiles.some((p) => p.id === setup.defaultProfile)
                ? "当前启动默认会清空，不自动换模型。"
                : "当前启动默认不变。") +
              "会话历史和正在运行的轮保持不变。" +
              (account
                ? "不会撤销共享账号授权。"
                : service.authKind === "google_adc"
                  ? "不会删除或修改本机 Google ADC。"
                  : "不清理系统密钥或环境变量。"),
          );
        }
        const result = checkedSetup(
          await query(
            {
              op: "modelServiceAction",
              repo,
              version: setup.version,
              serviceId,
              action,
              ...(action === "visibility" ? { visible: raw.visible } : {}),
            },
            { timeoutMs: 65_000, immediate: true },
          ),
        );
        const updated = result.services.find((s) => s.id === serviceId);
        if (action === "refresh" && updated)
          catalogNotices.set(serviceId, {
            version: result.version,
            error: updated.catalogError ?? null,
            code: updated.catalogErrorCode,
          });
        else catalogNotices.delete(serviceId);
        return result;
      });
    },
    modelProfileAction(
      k: unknown,
      version: unknown,
      raw: unknown,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const repo = resolveRepo(k);
      if (
        !object(raw) ||
        Object.keys(raw).some(
          (key) => !["profileId", "action", "visible"].includes(key),
        ) ||
        (raw.action !== "visibility" && raw.action !== "automaticBudget") ||
        (raw.action === "visibility"
          ? typeof raw.visible !== "boolean"
          : raw.visible !== undefined)
      )
        throw Error("invalid_model_setup");
      const profileId = modelSetupText(raw.profileId, 512);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        if (!setup.profiles.some((p) => p.id === profileId))
          throw Error("invalid_model_setup");
        return checkedSetup(
          await query({
            op:
              raw.action === "automaticBudget"
                ? "useAutomaticBudget"
                : "setModelVisibility",
            repo,
            version: setup.version,
            ...(raw.action === "automaticBudget"
              ? { profile: profileId }
              : { profileId, visible: raw.visible }),
          }),
        );
      });
    },
    probeModelSetup(
      k: unknown,
      version: unknown,
      raw: unknown,
      ...extra: unknown[]
    ) {
      noExtra(extra);
      const repo = resolveRepo(k),
        draft = validateModelSetupDraft(raw);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        const previous = setup.services.find(
          (service) => service.id === draft.serviceId,
        );
        if (
          draft.backend === "google_vertex" ||
          previous?.backend === "google_vertex"
        )
          throw Error("probe_destination");
        const scope = protectedKeyScope(repo, setup, keyTarget(draft));
        const endpoint = JSON.parse(scope)[4] as string;
        if (
          draft.auth.kind === "protected" &&
          (!input.protectedSupported || !setup.protectedStorage)
        )
          throw Error("protected_credential_unsupported");
        await confirm(
          "检查草稿连接？",
          endpoint +
            "\n会使用草稿凭据发出简短的模型请求，可能消耗 API 用量。不保存配置，不发送对话或项目内容。",
        );
        let auth: RecordValue = draft.auth;
        try {
          if (draft.auth.kind === "protected")
            auth = {
              kind: "protected",
              secret: input.protectedInput
                ? await input.protectedInput().consume(scope)
                : await requestProtectedSecret(),
            };
          const response = await query(
            {
              op: "probeModelSetup",
              repo,
              version: setup.version,
              draft: { ...draft, auth },
            },
            { timeoutMs: 60_000, immediate: true },
          );
          if (!object(response) || response.status !== "passed")
            throw Error("probe_failed");
          return { status: "passed" as const };
        } finally {
          if (auth.kind === "protected") auth.secret = undefined;
          if (draft.auth.kind === "protected")
            input.protectedInput?.().complete(scope, false);
        }
      });
    },
    probeModel(k: unknown, id: unknown, version: unknown, ...extra: unknown[]) {
      noExtra(extra);
      const repo = resolveRepo(k);
      const profileId = modelSetupText(id, 512);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        const profile = setup.profiles.find((entry) => entry.id === profileId);
        const service = setup.services.find(
          (entry) => entry.id === profile?.service,
        );
        if (!service || !service.visible || service.authKind === "account")
          throw Error("probe_profile");
        if (service.probeAvailable !== true) throw Error("probe_destination");
        const endpoint = checkedModelEndpoint(service.baseUrl);
        await confirm(
          "测试这个已保存的模型？",
          endpoint.origin +
            "\n" +
            endpoint.pathname +
            "\n会发出一条简短的模型请求，可能消耗少量 API 用量。不发送对话或项目内容。",
        );
        const result = await query(
          {
            op: "probeModel",
            repo,
            version: setup.version,
            profileId,
          },
          { timeoutMs: 60_000, immediate: true },
        );
        if (
          !object(result) ||
          result.status !== "passed" ||
          result.profileId !== profileId
        )
          throw Error("invalid_data_reply");
        return { status: "passed", profileId } satisfies ModelProbe;
      });
    },
    restoreModelConfig(k: unknown, version: unknown, ...extra: unknown[]) {
      noExtra(extra);
      const repo = resolveRepo(k);
      return exclusive(async () => {
        const setup = await versioned(repo, version);
        if (!setup.canRestore) throw Error("backup_unavailable");
        await confirm(
          "从备份恢复共享配置？",
          "会替换当前 CBA 的全局配置，影响之后使用该配置的操作。不会删除会话历史。",
        );
        return checkedSetup(
          await query({
            op: "restoreModelConfig",
            repo,
            version: setup.version,
          }),
        );
      });
    },
  };
}
