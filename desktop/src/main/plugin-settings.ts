import { visibleExternalPackage } from "./external-plugin-settings.ts";
import type {
  GoogleSetup,
  GoogleClientInput,
  PluginAction,
  PluginOption,
  PluginOptionValue,
  PluginSettings,
} from "../shared.ts";
import type { ProtectedKeyInput } from "./credential-input.ts";

type RecordValue = Record<string, unknown>;
type Options = {
  cliExcludedRepos(): string[];
  owner: () => unknown;
  query: (body: RecordValue) => Promise<unknown>;
  startOAuth: (
    version: string,
    server: string,
    pluginId: string,
    google?: GoogleClientInput,
    githubAttemptId?: string,
  ) => Promise<unknown>;
  cancelOAuth: (
    project: undefined,
    version: string,
    server: string,
  ) => Promise<void>;
  protectedInput: () => Pick<
    ProtectedKeyInput,
    "mount" | "consume" | "complete"
  >;
};

type OAuthTicket = {
  attemptId: string;
  server?: string;
  version: string;
  cancelled: boolean;
};
const actions: PluginAction[] = [
  "install",
  "enable",
  "disable",
  "uninstall",
  "retry_cleanup",
  "restore",
  "credential_save",
  "credential_clear",
  "set_options",
  "oauth_disconnect",
];
const status = [
  "not_installed",
  "enabled",
  "connected",
  "ready",
  "disabled",
  "error",
  "needs_setup",
  "auth_expired",
] as const;
const mcpStates = [
  "unavailable",
  "not_checked",
  "connected",
  "ready",
  "error",
  "disabled",
  "needs_setup",
  "auth_expired",
] as const;
const skillStates = [
  "mounted",
  "disabled",
  "not_installed",
  "unavailable",
  "error",
] as const;
const authKinds = [
  "optionalKey",
  "githubDevice",
  "oauth",
  "googleWorkspace",
  "none",
] as const;
const ghStates = [
  "notChecked",
  "notInstalled",
  "notAuthenticated",
  "authenticated",
  "unavailable",
] as const;
const authorizationStates = [
  "signedOut",
  "authorized",
  "expired",
  "unavailable",
] as const;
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
  if (!/^[a-z0-9][a-z0-9_.-]*$/.test(result)) throw invalid();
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

function list(value: unknown, maximum: number): unknown[] {
  if (!Array.isArray(value) || value.length > maximum) throw invalid();
  return value;
}
function unique<T extends { id: string }>(values: T[]) {
  if (new Set(values.map((item) => item.id)).size !== values.length)
    throw invalid();
  return values;
}
function visibleOptions(data: unknown): PluginOption[] {
  return unique(
    list(data, 16).map((item) => {
      const input = record(item);
      const common = {
        id: id(input.id),
        label: text(input.label, 128),
        ...(input.labelZh ? { labelZh: text(input.labelZh, 128) } : {}),
        ...(input.descriptionZh
          ? { descriptionZh: text(input.descriptionZh, 512) }
          : {}),
        ...(input.description
          ? { description: text(input.description, 512) }
          : {}),
      };
      if (input.kind === "toggle")
        return { ...common, kind: "toggle" as const, value: flag(input.value) };
      if (input.kind !== "multiSelect") throw invalid();
      const choices = unique(
        list(input.choices, 32).map((value) => {
          const choice = record(value);
          return {
            id: id(choice.id),
            label: text(choice.label, 128),
            ...(choice.labelZh ? { labelZh: text(choice.labelZh, 128) } : {}),
          };
        }),
      );
      const value = list(input.value, 32).map(id);
      if (
        new Set(value).size !== value.length ||
        value.some((v) => !choices.some((it) => it.id === v))
      )
        throw invalid();
      return { ...common, kind: "multiSelect" as const, value, choices };
    }),
  );
}
function optionsDraft(raw: unknown, catalog: PluginOption[]) {
  const entries = Object.entries(record(raw));
  if (!entries.length || entries.length > catalog.length) throw invalid();
  const values: [string, PluginOptionValue][] = entries.map(([key, value]) => {
    const definition = catalog.find((item) => item.id === key);
    if (!definition) throw invalid();
    if (definition.kind === "toggle") return [key, flag(value)];
    const selected = list(value, 32).map(id);
    if (
      new Set(selected).size !== selected.length ||
      selected.some((v) => !definition.choices.some((it) => it.id === v))
    )
      throw invalid();
    return [key, selected];
  });
  return Object.fromEntries(values);
}

function pluginDiagnostic(value: unknown) {
  return typeof value === "string" &&
    /^[a-zA-Z][a-zA-Z0-9_-]{0,96}$/.test(value)
    ? { diagnostic: value }
    : {};
}

function visibleGoogleSetup(value: unknown): GoogleSetup {
  const setup = record(value),
    write = record(setup.writeState);
  const callback = "http://127.0.0.1:42863/api/handoff/google/callback";
  if (setup.callback !== callback) throw invalid();
  const choices = ["ready", "needsAuthorization"] as const;
  return {
    callback,
    hasClient: flag(setup.hasClient),
    ...(setup.email == null ? {} : { email: text(setup.email, 320) }),
    gmail: flag(setup.gmail),
    drive: flag(setup.drive),
    writeState: {
      gmail: state(write.gmail, choices),
      drive: state(write.drive, choices),
    },
  };
}
const usesProtectedKey = (kind: PluginSettings["items"][number]["authKind"]) =>
  kind === "optionalKey";

function visibleToolDiagnostics(raw: unknown) {
  if (!Array.isArray(raw) || raw.length > 32) throw invalid();
  return raw.map((entry) => {
    const row = record(entry);
    const diagnostic = row.diagnostic == null ? null : record(row.diagnostic);
    return {
      name: text(row.name, 128),
      diagnostic: diagnostic
        ? {
            code: text(diagnostic.code, 80),
            path: diagnostic.path === "" ? "" : text(diagnostic.path, 256),
          }
        : null,
    };
  });
}

export function visiblePluginSnapshot(raw: unknown): PluginSettings {
  try {
    const value = record(raw);
    if (!Array.isArray(value.items)) throw invalid();
    return {
      version: text(value.version, 256),
      ...(Array.isArray(value.diagnostics)
        ? {
            diagnostics: value.diagnostics.map((entry) => {
              const row = record(entry);
              return { entry: text(row.entry, 160), code: text(row.code, 128) };
            }),
          }
        : {}),
      items: value.items.map((entry) => {
        const item = record(entry),
          skill = item.skill == null ? null : record(item.skill);
        const authKind = state(item.authKind, authKinds);
        if (item.source === "external") {
          if (authKind !== "none" || item.mcp || item.skill) throw invalid();
          const external = visibleExternalPackage(item, true);
          return {
            id: external.id,
            name: external.name,
            description: external.description ?? "",
            version: external.version ?? "",
            icon: "plug",
            authKind,
            external,
            options: [],
            ...(item.cleanupPending === undefined
              ? {}
              : { cleanupPending: flag(item.cleanupPending) }),
            installed: flag(item.installed),
            enabled: flag(item.enabled),
            hasCredential: flag(item.hasCredential),
            status: state(item.status, status),
            mcpStatus: state(item.mcpStatus, mcpStates),
            skillStatus: state(item.skillStatus, skillStates),
            ...pluginDiagnostic(item.diagnostic),
          };
        }
        if (
          authKind === "none" ||
          (item.source !== undefined && item.source !== "builtin")
        )
          throw invalid();
        const mcp = record(item.mcp);
        const google = authKind === "googleWorkspace";
        if (
          mcp.transport !== (google ? "google" : "streamable_http") ||
          (!google && item.google != null) ||
          !Array.isArray(mcp.enabledTools)
        )
          throw invalid();
        return {
          id: id(item.id),
          name: text(item.name, 128),
          ...(item.toolDiagnostics == null
            ? {}
            : {
                toolDiagnostics: visibleToolDiagnostics(item.toolDiagnostics),
              }),
          description: text(item.description, 1024),
          ...(item.descriptionZh
            ? { descriptionZh: text(item.descriptionZh, 1024) }
            : {}),
          ...(item.localCli === undefined
            ? {}
            : { localCli: flag(item.localCli) }),
          ...(item.id === "github" && authKind === "githubDevice"
            ? {
                ...(item.githubDeviceLogin === true
                  ? { githubDeviceLogin: true }
                  : {}),
                ...(item.githubDeviceConnected === true
                  ? { githubDeviceConnected: true }
                  : {}),
              }
            : {}),
          version: text(item.version, 64),
          ...(item.homepage ? { homepage: https(item.homepage) } : {}),
          icon: item.icon ? id(item.icon) : "plug",
          authKind,
          ...(google ? { google: visibleGoogleSetup(item.google) } : {}),
          options: visibleOptions(item.options),
          ...(item.ghStatus == null
            ? {}
            : { ghStatus: state(item.ghStatus, ghStates) }),
          ...(item.authorization == null
            ? {}
            : {
                authorization: state(item.authorization, authorizationStates),
              }),
          ...(item.cleanupPending === undefined
            ? {}
            : { cleanupPending: flag(item.cleanupPending) }),
          installed: flag(item.installed),
          enabled: flag(item.enabled),
          hasCredential: flag(item.hasCredential),
          status: state(item.status, status),
          mcpStatus: state(item.mcpStatus, mcpStates),
          skillStatus: state(item.skillStatus, skillStates),
          // Keep returned diagnostics categorical; never bridge free text from a server.
          ...pluginDiagnostic(item.diagnostic),
          mcp: {
            id: id(mcp.id),
            enabledTools: mcp.enabledTools.map((tool) => text(tool, 128)),
            ...(google
              ? { transport: "google" as const }
              : {
                  transport: "streamable_http" as const,
                  endpoint: https(mcp.endpoint),
                }),
          },
          ...(skill
            ? {
                skill: {
                  name: text(skill.name, 128),
                  description: text(skill.description, 1024),
                },
              }
            : {}),
        };
      }),
    };
  } catch {
    throw Error("invalid_data_reply");
  }
}

export function createPluginSettingsHandlers(deps: Options) {
  const snapshot = async () =>
    visiblePluginSnapshot(await deps.query({ op: "pluginsSettings" }));
  const owned = (owner: unknown) => {
    if (owner !== deps.owner()) throw Error("confirmation_cancelled");
  };
  const scope = (version: string, pluginId: string) =>
    JSON.stringify(["plugin_credential", version, pluginId]);

  async function installed(owner: unknown, version: string, pluginId: string) {
    const current = await snapshot();
    owned(owner);
    if (current.version !== version) throw Error("version_conflict");
    const item = current.items.find(
      (item) => item.id === pluginId && item.installed,
    );
    if (!item) throw Error("plugin_not_installed");
    return item;
  }

  let oauth: OAuthTicket | undefined;
  return {
    async pluginsSettings(_project: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      const result = await snapshot();
      owned(owner);
      return result;
    },
    async pluginsWrite(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      rawAction: unknown,
      ...extra: unknown[]
    ) {
      const owner = deps.owner(),
        version = text(revision, 256);
      const pluginId = id(rawId),
        action = state(rawAction, actions);
      if (action === "set_options" ? extra.length !== 1 : extra.length > 0)
        throw invalid();
      const request: RecordValue = {
        op: "pluginsWrite",
        version,
        pluginId,
        action,
      };
      if (action === "set_options") {
        const item = await installed(owner, version, pluginId);
        request.options = optionsDraft(extra[0], item.options);
      }
      if (action !== "credential_save") {
        const result = visiblePluginSnapshot(await deps.query(request));
        owned(owner);
        return result;
      }
      const item = await installed(owner, version, pluginId);
      if (!usesProtectedKey(item.authKind)) throw invalid();
      const field = deps.protectedInput(),
        target = scope(version, pluginId);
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
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        version = text(revision, 256),
        pluginId = id(rawId);
      owned(owner);
      if (pluginId === "google-workspace") throw invalid();
      const result = visiblePluginSnapshot(
        await deps.query({
          op: "pluginsCheck",

          version,
          pluginId,
        }),
      );
      owned(owner);
      return result;
    },
    async pluginsGhStatus(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        version = text(revision, 256),
        pluginId = id(rawId);
      const item = await installed(owner, version, pluginId);
      if (!item.localCli || item.authKind !== "githubDevice") throw invalid();
      const excludedRepos = deps.cliExcludedRepos();
      const result = record(
        await deps.query({
          op: "pluginsGhStatus",
          ...(excludedRepos.length ? { excludedRepos } : {}),
          version,
          pluginId,
        }),
      );
      owned(owner);
      return { status: state(result.status, ghStates) };
    },
    async pluginsOAuthStart(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      rawAttempt: unknown,
      client?: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        version = text(revision, 256),
        pluginId = id(rawId),
        attemptId = text(rawAttempt, 80);
      if (!/^[a-zA-Z0-9-]+$/.test(attemptId) || oauth)
        throw Error("oauth_in_progress");
      const ticket: OAuthTicket = {
        attemptId,
        version,
        cancelled: false,
      };
      oauth = ticket;
      try {
        const item = await installed(owner, version, pluginId);
        const githubLogin =
          item.githubDeviceLogin &&
          item.mcp?.id === "clew_github" &&
          (!item.githubDeviceConnected || item.status === "auth_expired");
        const oauthLogin =
          item.authKind === "oauth" &&
          (item.authorization === "signedOut" ||
            item.authorization === "expired");
        const isGoogle =
          item.id === "google-workspace" &&
          item.authKind === "googleWorkspace" &&
          item.mcp?.id === "clew_google_workspace";
        if (client !== undefined && !isGoogle) throw invalid();
        let credentials: GoogleClientInput | undefined;
        if (client !== undefined) {
          const v = record(client);
          credentials = {
            clientId:
              v.clientId === "" && item.google?.hasClient
                ? ""
                : text(v.clientId, 512),
            clientSecret: text(v.clientSecret, 2048),
            desktop: v.desktop === true,
          };
        }
        if (
          !item.mcp ||
          !item.enabled ||
          item.authorization === "unavailable" ||
          (!githubLogin && !oauthLogin && !isGoogle)
        )
          throw invalid();
        if (ticket.cancelled) throw Error("oauth_cancelled");
        ticket.server = item.mcp.id;
        await deps.startOAuth(
          version,
          ticket.server,
          item.id,
          credentials,
          githubLogin ? attemptId : undefined,
        );
        owned(owner);
        if (ticket.cancelled) throw Error("oauth_cancelled");
        const result = await snapshot();
        owned(owner);
        return result;
      } finally {
        if (oauth === ticket) oauth = undefined;
      }
    },
    async pluginsOAuthCancel(rawAttempt: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      const attemptId = text(rawAttempt, 80);
      if (oauth?.attemptId !== attemptId) return;
      oauth.cancelled = true;
      if (oauth.server)
        await deps.cancelOAuth(undefined, oauth.version, oauth.server);
    },
    async pluginProtectedKeyMount(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      fieldId: unknown,
      bounds: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = deps.owner(),
        version = text(revision, 256),
        pluginId = id(rawId);
      const item = await installed(owner, version, pluginId);
      if (!usesProtectedKey(item.authKind)) throw invalid();
      // The existing native WebContents validates field identity and viewport bounds.
      return deps
        .protectedInput()
        .mount(scope(version, pluginId), fieldId, bounds, "apiKey");
    },
  };
}
