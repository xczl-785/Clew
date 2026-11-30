import type {
  ModelProbe,
  ModelSetup,
  ModelSetupDraft,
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
        if (value !== "chat_completions" && value !== "responses")
          throw Error("invalid_model_setup");
        result.protocol = value;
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
        auth.kind !== "protected")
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

function checkedSetup(raw: unknown): ModelSetup {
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
      "backend",
      "credentialStatus",
      "reasoningLevels",
      "reasoningSource",
      "protocol",
      "contextWindowTokens",
      "maxOutputTokens",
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
    services: rows(raw.services, [
      "id",
      "backend",
      "displayName",
      "baseUrl",
      "authKind",
      "probeAvailable",
      "credentialStatus",
      "visible",
      "reasoningDialect",
      "reasoningLevels",
    ]),
    providers: rows(raw.providers, [
      "backend",
      "label",
      "baseUrl",
      "protocols",
    ]),
  } as ModelSetup;
}

export function createModelSetupHandlers(input: {
  resolveRepo: (projectId: unknown) => string | undefined;
  query: Query;
  confirm: Confirm;
  requestProtectedSecret: () => Promise<string>;
  protectedSupported: boolean;
}) {
  const { resolveRepo, query, confirm, requestProtectedSecret } = input;
  let active = false;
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
    return checkedSetup(await query({ op: "modelSettings", repo }));
  }
  async function versioned(repo: string | undefined, expected: unknown) {
    const version = modelSetupText(expected, 256);
    const setup = await snapshot(repo);
    if (setup.version !== version) throw Error("version_conflict");
    return setup;
  }

  return {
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
        try {
          if (draft.auth.kind === "protected")
            auth = {
              kind: "protected",
              secret: await requestProtectedSecret(),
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
          return { ...saved, savedProfileId } satisfies SavedModelSetup;
        } finally {
          if (auth.kind === "protected") auth.secret = undefined;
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
