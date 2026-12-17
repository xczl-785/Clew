import type { PluginAction, PluginSettings } from "../shared.ts";
import type { ProtectedKeyInput } from "./credential-input.ts";

type RecordValue = Record<string, unknown>;
type Options = {
  resolveRepo: (project: unknown) => string | undefined;
  checkRepo: (project: string) => Promise<string>;
  owner: () => unknown;
  query: (body: RecordValue) => Promise<unknown>;
  protectedInput: () => Pick<
    ProtectedKeyInput,
    "mount" | "consume" | "complete"
  >;
};

const actions: PluginAction[] = [
  "install",
  "enable",
  "disable",
  "uninstall",
  "credential_save",
  "credential_clear",
];
const status = [
  "not_installed",
  "enabled",
  "connected",
  "disabled",
  "error",
] as const;
const mcpStates = [
  "unavailable",
  "not_checked",
  "connected",
  "error",
  "disabled",
] as const;
const skillStates = ["mounted", "disabled", "not_installed", "error"] as const;
const invalid = () => Error("invalid_plugin_request");

function record(value: unknown): RecordValue {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw invalid();
  return value as RecordValue;
}

function text(value: unknown, limit: number) {
  if (
    typeof value !== "string" ||
    !value ||
    value.length > limit ||
    /[\p{Cc}\p{Cf}]/u.test(value)
  )
    throw invalid();
  return value;
}

function id(value: unknown) {
  const result = text(value, 96);
  if (!/^[a-z0-9][a-z0-9_-]*$/.test(result)) throw invalid();
  return result;
}

function flag(value: unknown) {
  if (typeof value !== "boolean") throw invalid();
  return value;
}

function state<S extends string>(value: unknown, allowed: readonly S[]): S {
  const found = allowed.find((candidate) => candidate === value);
  if (!found) throw invalid();
  return found;
}

function https(value: unknown) {
  const url = new URL(text(value, 2048));
  if (
    url.protocol !== "https:" ||
    url.username ||
    url.password ||
    url.hash ||
    url.search
  )
    throw invalid();
  return url.href;
}

export function visiblePluginSnapshot(raw: unknown): PluginSettings {
  try {
    const value = record(raw);
    if (!Array.isArray(value.items) || value.items.length > 32) throw invalid();
    return {
      version: text(value.version, 256),
      items: value.items.map((entry) => {
        const item = record(entry),
          mcp = record(item.mcp),
          skill = record(item.skill);
        if (
          mcp.transport !== "streamable_http" ||
          !Array.isArray(mcp.enabledTools) ||
          mcp.enabledTools.length > 32
        )
          throw invalid();
        return {
          id: id(item.id),
          name: text(item.name, 128),
          description: text(item.description, 1024),
          version: text(item.version, 64),
          ...(item.homepage ? { homepage: https(item.homepage) } : {}),
          installed: flag(item.installed),
          enabled: flag(item.enabled),
          hasCredential: flag(item.hasCredential),
          status: state(item.status, status),
          mcpStatus: state(item.mcpStatus, mcpStates),
          skillStatus: state(item.skillStatus, skillStates),
          // Keep returned diagnostics categorical; never bridge free text from a server.
          ...(typeof item.diagnostic === "string" &&
          /^[a-zA-Z][a-zA-Z0-9_-]{0,96}$/.test(item.diagnostic)
            ? { diagnostic: item.diagnostic }
            : {}),
          mcp: {
            id: id(mcp.id),
            transport: "streamable_http" as const,
            endpoint: https(mcp.endpoint),
            enabledTools: mcp.enabledTools.map((tool) => text(tool, 128)),
          },
          skill: {
            name: text(skill.name, 128),
            description: text(skill.description, 1024),
          },
        };
      }),
    };
  } catch {
    throw Error("invalid_data_reply");
  }
}

export function createPluginSettingsHandlers(deps: Options) {
  const snapshot = async (repo: string | undefined) =>
    visiblePluginSnapshot(await deps.query({ op: "pluginsSettings", repo }));
  const owned = (owner: unknown) => {
    if (owner !== deps.owner()) throw Error("confirmation_cancelled");
  };
  const scope = (repo: string | undefined, version: string, pluginId: string) =>
    JSON.stringify(["plugin_credential", repo ?? null, version, pluginId]);

  async function installed(
    owner: unknown,
    repo: string | undefined,
    version: string,
    pluginId: string,
  ) {
    const current = await snapshot(repo);
    owned(owner);
    if (current.version !== version) throw Error("version_conflict");
    if (!current.items.some((item) => item.id === pluginId && item.installed))
      throw Error("plugin_not_installed");
  }

  return {
    async pluginsSettings(project: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      const result = await snapshot(deps.resolveRepo(project));
      owned(owner);
      return result;
    },
    async pluginsWrite(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawAction: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        repo = deps.resolveRepo(project),
        version = text(revision, 256);
      const pluginId = id(rawId),
        action = state(rawAction, actions);
      const request: RecordValue = {
        op: "pluginsWrite",
        repo,
        version,
        pluginId,
        action,
      };
      if (action !== "credential_save") {
        const result = visiblePluginSnapshot(await deps.query(request));
        owned(owner);
        return result;
      }
      await installed(owner, repo, version, pluginId);
      const field = deps.protectedInput(),
        target = scope(repo, version, pluginId);
      let saved = false;
      try {
        request.secret = await field.consume(target);
        owned(owner);
        const result = visiblePluginSnapshot(await deps.query(request));
        saved = true;
        owned(owner);
        return result;
      } finally {
        delete request.secret;
        field.complete(target, saved);
      }
    },
    async pluginsCheck(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length || typeof project !== "string") throw invalid();
      const owner = deps.owner(),
        version = text(revision, 256),
        pluginId = id(rawId);
      const repo = await deps.checkRepo(project);
      owned(owner);
      const result = visiblePluginSnapshot(
        await deps.query({ op: "pluginsCheck", repo, version, pluginId }),
      );
      owned(owner);
      return result;
    },
    async pluginProtectedKeyMount(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      fieldId: unknown,
      bounds: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        repo = deps.resolveRepo(project),
        version = text(revision, 256),
        pluginId = id(rawId);
      await installed(owner, repo, version, pluginId);
      // The existing native WebContents validates field identity and viewport bounds.
      return deps
        .protectedInput()
        .mount(scope(repo, version, pluginId), fieldId, bounds);
    },
  };
}
