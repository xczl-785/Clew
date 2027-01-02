import type {
  GithubLoginProgress,
  GoogleClientInput,
  McpDestination,
  McpEdit,
  McpProbeReport,
  McpRuntimeStatus,
  McpSettings,
} from "../shared.ts";
import type { McpBrowserHandoff, McpProbeFlight } from "./transport.ts";

type Obj = Record<string, unknown>;
type ProbeRequest = { repo?: string; version: string; id: string };
type CheckAttempt = { projectId?: string; cancelled: boolean };
type Intent = "check" | "enable";
type Owner = {
  valid(): boolean;
  githubLoginProgress(progress: GithubLoginProgress): void;
  confirm(intent: Intent, id: string): Promise<boolean>;
  openAuthorization(
    id: string,
    url: URL,
    checked: () => Promise<void>,
    githubCode?: string,
  ): Promise<void>;
};
type Dependencies = {
  owner(): Owner;
  checkRepo(projectId: string): Promise<string>;
  query(request: Obj): Promise<unknown>;
  startProbe(request: ProbeRequest): McpProbeFlight;
  startLogin(
    request: ProbeRequest & { pluginId?: string; google?: GoogleClientInput },
    open: (handoff: McpBrowserHandoff) => Promise<void>,
  ): McpProbeFlight;
};

const invalid = () => Error("invalid_mcp_edit");
const externalManaged = (owner: string | undefined) =>
  !!owner?.startsWith("external-plugin:");
const managed = (owner: string | undefined) =>
  !!owner?.startsWith("plugin:") || externalManaged(owner);
const control = /[\p{Cc}\p{Cf}]/u;
function record(raw: unknown, keys?: readonly string[]): Obj {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw invalid();
  const obj = raw as Obj;
  if (keys && Object.keys(obj).some((key) => !keys.includes(key)))
    throw invalid();
  return obj;
}
function revision(value: unknown): string {
  if (typeof value !== "string" || !/^(missing|[a-f0-9]{64})$/.test(value))
    throw invalid();
  return value;
}
function name(value: unknown, max = 32): string {
  if (
    typeof value !== "string" ||
    value.length > max ||
    !/^[A-Za-z0-9][A-Za-z0-9_.-]*$/.test(value)
  )
    throw invalid();
  return value;
}
function literal(
  value: unknown,
  max: number,
  empty = false,
  argv = false,
): string {
  if (
    typeof value !== "string" ||
    value.length > max ||
    Buffer.byteLength(value) > max ||
    (!empty && !value.trim()) ||
    (argv ? value.includes("\0") : control.test(value))
  )
    throw invalid();
  return value;
}
function list<T>(
  value: unknown,
  max: number | null,
  check: (v: unknown) => T,
): T[] {
  if (!Array.isArray(value) || (max !== null && value.length > max))
    throw invalid();
  return Array.from(value, check);
}
function boolean(value: unknown): boolean {
  if (typeof value !== "boolean") throw invalid();
  return value;
}
function tools(value: unknown): string[] {
  const checked = list(value, null, toolName);
  if (new Set(checked).size !== checked.length) throw invalid();
  return checked;
}
function toolName(value: unknown) {
  if (typeof value !== "string" || !/^[A-Za-z0-9_.-]{1,128}$/.test(value))
    throw invalid();
  return value;
}
function envName(value: unknown): string {
  const entry = literal(value, 128);
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(entry)) throw invalid();
  return entry;
}

function destination(raw: unknown): McpDestination {
  const v = record(raw);
  if (v.transport === "streamable_http") {
    record(v, ["transport", "url", "oauth"]);
    const result: McpDestination = {
      transport: v.transport,
      url: literal(v.url, 2048),
    };
    if (v.oauth !== undefined) {
      const oauth = record(v.oauth, ["issuer", "clientId"]);
      result.oauth = {
        issuer:
          oauth.issuer === undefined ? undefined : literal(oauth.issuer, 2048),
        clientId:
          oauth.clientId === undefined
            ? undefined
            : literal(oauth.clientId, 512),
      };
    }
    return result;
  }
  if (v.transport !== "stdio") throw invalid();
  record(v, ["transport", "command", "args", "cwd", "envVars"]);
  const args =
    v.args === undefined
      ? undefined
      : list(v.args, 64, (arg) => literal(arg, 4096, true, true));
  if (
    args &&
    args.reduce((sum, arg) => sum + Buffer.byteLength(arg), 0) > 16 * 1024
  )
    throw invalid();
  return {
    transport: v.transport,
    command: literal(v.command, 4096),
    args,
    cwd: v.cwd === undefined ? undefined : literal(v.cwd, 4096),
    envVars: v.envVars === undefined ? undefined : list(v.envVars, 32, envName),
  };
}

// No confirmation flags, path targets, tokens, environment values, or timeout
// controls cross from the ordinary renderer. Rust is authoritative for the
// detailed transport/config policy, including path boundaries and reserved vars.
export function checkedMcpEdit(raw: unknown): McpEdit {
  const v = record(raw);
  const id = name(v.id);
  switch (v.action) {
    case "add":
      record(v, ["action", "id", "destination"]);
      return { action: v.action, id, destination: destination(v.destination) };
    case "update":
      record(v, [
        "action",
        "id",
        "destination",
        "enabledTools",
        "deniedTools",
        "allowResources",
      ]);
      if (
        (v.enabledTools !== undefined && v.deniedTools !== undefined) ||
        (v.destination === undefined &&
          v.enabledTools === undefined &&
          v.deniedTools === undefined &&
          v.allowResources === undefined)
      )
        throw invalid();
      return {
        action: v.action,
        id,
        destination:
          v.destination === undefined ? undefined : destination(v.destination),
        enabledTools:
          v.enabledTools === undefined ? undefined : tools(v.enabledTools),
        ...(v.deniedTools === undefined
          ? {}
          : { deniedTools: tools(v.deniedTools) }),
        allowResources:
          v.allowResources === undefined
            ? undefined
            : boolean(v.allowResources),
      };
    case "setTrustReadOnlyHints":
      record(v, ["action", "id", "trusted"]);
      return { action: v.action, id, trusted: boolean(v.trusted) };
    case "setEnabled":
      record(v, ["action", "id", "enabled"]);
      return { action: v.action, id, enabled: boolean(v.enabled) };
    case "remove":
      record(v, ["action", "id"]);
      return { action: v.action, id };
    default:
      throw invalid();
  }
}
function visibleSnapshot(raw: unknown): McpSettings {
  // Explicit reconstruction keeps any future Rust-only fields off the bridge.
  try {
    const v = record(raw);
    return {
      version: revision(v.version),
      servers: list(v.servers, null, (entry) => {
        const row = record(entry);
        if (
          row.transport !== "stdio" &&
          row.transport !== "streamable_http" &&
          row.transport !== "google"
        )
          throw invalid();
        const out: McpSettings["servers"][number] = {
          id:
            typeof row.id === "string"
              ? row.id
              : (() => {
                  throw invalid();
                })(),
          transport: row.transport,
          enabled: boolean(row.enabled),
          enabledTools: tools(row.enabledTools),
          ...(row.deniedTools == null
            ? {}
            : { deniedTools: tools(row.deniedTools) }),
          allowResources: boolean(row.allowResources),
        };
        if (row.trustReadOnlyHints !== undefined)
          out.trustReadOnlyHints = boolean(row.trustReadOnlyHints);
        if (row.configurationError !== undefined) {
          if (row.configurationError !== "invalid_configuration")
            throw invalid();
          out.configurationError = row.configurationError;
        }
        if (row.owner !== undefined) {
          const owner = literal(row.owner, 128);
          if (
            owner !== "manual" &&
            !/^(?:external-)?plugin:[a-z0-9][a-z0-9_.-]*$/.test(owner)
          )
            throw invalid();
          out.owner = owner;
        }
        if (row.transport === "google" && !out.owner?.startsWith("plugin:"))
          throw invalid();
        if (row.transport === "streamable_http") {
          if (row.httpOrigin !== undefined) {
            const origin = literal(row.httpOrigin, 2048);
            const url = new URL(origin);
            if (
              (url.protocol !== "https:" && url.protocol !== "http:") ||
              url.origin !== origin
            )
              throw invalid();
            out.httpOrigin = origin;
          } else if (!out.configurationError) throw invalid();
          if (row.authorization !== undefined) {
            const status = row.authorization;
            if (
              status !== "signedOut" &&
              status !== "authorized" &&
              status !== "reauthorizationRequired" &&
              status !== "unavailable"
            )
              throw invalid();
            out.authorization = status;
          }
        }
        return out;
      }),
    };
  } catch {
    throw Error("invalid_data_reply");
  }
}
export function visibleMcpRuntimeStatus(raw: unknown): McpRuntimeStatus {
  const status = record(raw);
  const code = (value: unknown) => {
    if (typeof value !== "string" || !/^Mcp[A-Za-z0-9]{1,80}$/.test(value))
      throw Error("invalid_mcp_runtime_status");
    return value;
  };
  switch (status.state) {
    case "inactive":
    case "pending":
    case "refreshing":
    case "ready":
      return { state: status.state };
    case "partial": {
      const entries = Object.entries(record(status.serverErrors));
      if (!entries.length) throw Error("invalid_mcp_runtime_status");
      return {
        state: "partial",
        serverErrors: Object.fromEntries(
          entries.map(([id, error]) => [name(id), code(error)]),
        ),
      };
    }
    case "failed":
      return { state: "failed", code: code(status.code) };
    default:
      throw Error("invalid_mcp_runtime_status");
  }
}
export function visibleMcpProbeTools(raw: unknown): McpProbeReport["tools"] {
  return list(raw, 256, (entry) => {
    const tool = record(entry);
    if (
      tool.description != null &&
      (typeof tool.description !== "string" ||
        Buffer.byteLength(tool.description) > 2048)
    )
      throw invalid();
    return {
      name: toolName(tool.name),
      schemaSupported: boolean(tool.schemaSupported),
      ...(tool.description == null
        ? {}
        : {
            description: tool.description
              .replace(/[\p{Cc}\p{Cf}]/gu, " ")
              .trim(),
          }),
      ...(tool.schemaDiagnostic == null
        ? {}
        : {
            schemaDiagnostic: {
              code: name(record(tool.schemaDiagnostic).code, 80),
              path: literal(record(tool.schemaDiagnostic).path, 1024, true),
            },
          }),
    };
  });
}
function visibleReport(raw: unknown): McpProbeReport {
  try {
    const v = record(raw);
    const { status, code, cleanup } = v;
    if (
      (status !== "available" &&
        status !== "unavailable" &&
        status !== "unsupportedPlatform" &&
        status !== "policyDenied" &&
        status !== "cancelled" &&
        status !== "needsAuthorization" &&
        status !== "insufficientScope") ||
      (cleanup !== "notStarted" &&
        cleanup !== "processGroupReclaimed" &&
        cleanup !== "transportClosed" &&
        cleanup !== "unconfirmed") ||
      (code !== null &&
        (typeof code !== "string" ||
          !/^(?:Mcp|OAuth)[A-Za-z0-9]{1,80}$/.test(code)))
    )
      throw invalid();
    const visibleTools = visibleMcpProbeTools(v.tools);
    if (
      status === "available"
        ? code !== null ||
          (cleanup !== "processGroupReclaimed" && cleanup !== "transportClosed")
        : visibleTools.length !== 0 || code === null
    )
      throw invalid();
    const visible: McpProbeReport = {
      status,
      code,
      cleanup,
      tools: visibleTools,
    };
    if (v.stderrTail != null) {
      if (
        typeof v.stderrTail !== "string" ||
        Buffer.byteLength(v.stderrTail) > 8192
      )
        throw invalid();
      visible.stderrTail = v.stderrTail.replace(/[\p{Cc}\p{Cf}]/gu, (c) =>
        c === "\n" || c === "\t" ? c : " ",
      );
    }
    if (v.resources !== undefined) {
      if (
        status !== "available" ||
        (v.resources !== "advertised" && v.resources !== "notAdvertised")
      )
        throw invalid();
      visible.resources = v.resources;
    }
    return visible;
  } catch {
    throw Error("invalid_data_reply");
  }
}

export function checkedMcpAuthorizationUrl(raw: string): URL {
  if (raw.length > 16 * 1024 || control.test(raw) || raw.includes("\\"))
    throw Error("oauth_policy_denied");
  try {
    const url = new URL(raw);
    const host = url.hostname;
    // The Rust authority has checked metadata and binding. Permit the same
    // HTTPS and explicit loopback HTTP destinations at the browser handoff.
    if (
      (url.protocol !== "https:" &&
        !(
          url.protocol === "http:" &&
          ["localhost", "127.0.0.1", "[::1]"].includes(host)
        )) ||
      url.username ||
      url.password ||
      url.hash ||
      !url.search
    )
      throw Error();
    return url;
  } catch {
    throw Error("oauth_policy_denied");
  }
}

export function createMcpSettingsHandlers(deps: Dependencies) {
  let checking: CheckAttempt | undefined;
  let login: { version: string; id: string; cancelled: boolean } | undefined;
  let flight: { projectId?: string; ticket: McpProbeFlight } | undefined;
  let confirming = false;

  const assertOwner = (owner: Owner) => {
    if (!owner.valid()) throw Error("confirmation_cancelled");
  };
  function cancel(projectId?: string): Promise<void> {
    if (
      checking &&
      (projectId === undefined || checking.projectId === projectId)
    )
      checking.cancelled = true;
    if (login && projectId === undefined) login.cancelled = true;
    if (flight && (projectId === undefined || flight.projectId === projectId)) {
      flight.ticket.cancel();
      return flight.ticket.closed;
    }
    return Promise.resolve();
  }
  async function ask(owner: Owner, intent: Intent, id: string) {
    assertOwner(owner);
    if (confirming) throw Error("mcp_confirmation_in_progress");
    confirming = true;
    try {
      if (!(await owner.confirm(intent, id)))
        throw Error("confirmation_cancelled");
      assertOwner(owner);
    } finally {
      confirming = false;
    }
  }
  const snapshot = async () =>
    visibleSnapshot(await deps.query({ op: "mcpSettings" }));
  async function saved(version: string, id: string) {
    const state = await snapshot();
    if (state.version !== version) throw Error("version_conflict");
    const selected = state.servers.find((server) => server.id === id);
    if (!selected) throw Error("mcp_server_not_found");
    return selected;
  }

  // Only the trusted plugin route can provide an expected plugin owner.
  async function loginServer(
    rawVersion: unknown,
    rawId: unknown,
    pluginId?: string,
    expectedOwner?: string,
    google?: GoogleClientInput,
    githubAttemptId?: string,
  ) {
    const version = revision(rawVersion),
      id = name(rawId),
      owner = deps.owner();
    if (checking || login || flight) throw Error("mcp_check_in_progress");
    const request = { version, id, cancelled: false };
    login = request;
    let browserHandoffLive = true;
    const current = () => {
      if (login !== request || request.cancelled || !owner.valid())
        throw Error("oauth_cancelled");
    };
    const currentBrowser = () => {
      current();
      if (!browserHandoffLive) throw Error("oauth_cancelled");
    };
    try {
      const workspace =
        expectedOwner === "plugin:google-workspace" &&
        id === "clew_google_workspace";
      const owned = async () => {
        const state = await saved(version, id);
        if (
          expectedOwner ? state.owner !== expectedOwner : managed(state.owner)
        )
          throw Error("mcp_plugin_owner_mismatch");
        return state;
      };
      const state = workspace ? undefined : await owned();
      const github = expectedOwner === "plugin:github" && id === "clew_github";
      if (
        state &&
        (state.transport !== "streamable_http" ||
          (!github && !state.authorization))
      )
        throw Error("oauth_invalid_configuration");
      if (state?.authorization === "authorized")
        throw Error("oauth_already_authorized");
      if (state?.authorization === "unavailable") throw Error("oauth_storage");
      current();
      const checked = async () => {
        currentBrowser();
        if (!workspace) await owned();
        currentBrowser();
      };
      const started = deps.startLogin(
        {
          version,
          id,
          ...(pluginId === undefined ? {} : { pluginId }),
          ...(google ? { google } : {}),
        },
        async (handoff) => {
          current();
          if (github !== (typeof handoff !== "string"))
            throw Error("invalid_data_reply");
          const safe =
            typeof handoff === "string"
              ? checkedMcpAuthorizationUrl(handoff)
              : new URL("https://github.com/login/device");
          await checked();
          if (confirming) throw Error("mcp_confirmation_in_progress");
          confirming = true;
          try {
            if (github && githubAttemptId)
              owner.githubLoginProgress({
                attemptId: githubAttemptId,
                phase: "confirming",
              });
            await owner.openAuthorization(
              id,
              safe,
              checked,
              typeof handoff === "string" ? undefined : handoff.githubUserCode,
            );
          } finally {
            confirming = false;
          }
          current();
          if (github && githubAttemptId && browserHandoffLive)
            owner.githubLoginProgress({
              attemptId: githubAttemptId,
              phase: "browser",
            });
        },
      );
      flight = { ticket: started };
      void started.closed.then(() => {
        browserHandoffLive = false;
        if (flight?.ticket === started) flight = undefined;
      });
      const reply = await started.result;
      current();
      if (github || workspace) {
        if (record(reply, ["authorized"]).authorized !== true)
          throw Error("invalid_data_reply");
        // The plugin route reloads its snapshot after credential rotation.
        return;
      }
      const result = visibleSnapshot(reply);
      if (result.version !== version) throw Error("version_conflict");
      return result;
    } finally {
      browserHandoffLive = false;
      if (login === request) login = undefined;
    }
  }

  const routes = {
    mcpSettings: async (_projectId: unknown, ...extra: unknown[]) => {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      const data = await snapshot();
      assertOwner(owner);
      return data;
    },
    mcpWrite: async (
      projectId: unknown,
      rawVersion: unknown,
      rawEdit: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      let repo: string | undefined;
      const version = revision(rawVersion);
      const edit = checkedMcpEdit(rawEdit);
      if (edit.action === "setEnabled" && edit.enabled) {
        const state = await saved(version, edit.id);
        assertOwner(owner);
        if (!state.enabled && state.transport === "stdio") {
          if (
            state.deniedTools === undefined &&
            !state.enabledTools.length &&
            !state.allowResources
          )
            throw Error("mcp_tools_required");
          if (typeof projectId !== "string")
            throw Error("mcp_project_required");
          repo = await deps.checkRepo(projectId);
          await ask(owner, "enable", state.id);
          if (repo !== (await deps.checkRepo(projectId)))
            throw Error("mcp_project_required");
        }
      }
      assertOwner(owner);
      // The confirmation authorizes exactly the saved version, not whatever
      // another writer might replace while the dialog is showing.
      return visibleSnapshot(
        await deps.query({
          op: "mcpWrite",
          ...(repo ? { repo } : {}),
          version,
          edit,
        }),
      );
    },
    mcpLogin: async (
      _project: unknown,
      version: unknown,
      id: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      return loginServer(version, id);
    },
    mcpCancelLogin: async (
      _project: unknown,
      rawVersion: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      const version = revision(rawVersion),
        id = name(rawId);
      const attempt = login;
      if (attempt && attempt.version === version && attempt.id === id)
        await cancel();
    },
    mcpLogout: async (
      _projectId: unknown,
      rawVersion: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      const version = revision(rawVersion),
        id = name(rawId);
      const state = await saved(version, id);
      if (managed(state.owner)) throw Error("mcp_plugin_managed");
      if (state.transport !== "streamable_http" || !state.authorization)
        throw Error("oauth_invalid_configuration");
      assertOwner(owner);
      // Login completion is separately fenced by the authoritative local vault.
      if (login?.id === id) void cancel();
      return visibleSnapshot(
        await deps.query({ op: "mcpLogout", version, id }),
      );
    },
    mcpCheck: async (
      rawProject: unknown,
      rawVersion: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      const projectId = typeof rawProject === "string" ? rawProject : undefined;
      const version = revision(rawVersion);
      const id = name(rawId);
      const owner = deps.owner();
      if (checking || flight || login) throw Error("mcp_check_in_progress");
      const request: CheckAttempt = { cancelled: false };
      checking = request;
      const current = () => {
        if (request.cancelled) throw Error("confirmation_cancelled");
        assertOwner(owner);
      };
      try {
        const state = await saved(version, id);
        current();
        if (state.transport === "google" || externalManaged(state.owner))
          throw Error("mcp_plugin_managed");
        // Only a saved local command gets a project path. The renderer
        // cannot supply a destination or LAN/STDIO execution authority.
        let repo: string | undefined;
        const registered = async () => {
          if (projectId === undefined) throw Error("mcp_project_required");
          return deps.checkRepo(projectId);
        };
        if (state.transport === "stdio") {
          request.projectId = projectId;
          repo = await registered();
          await ask(owner, "check", state.id);
          if (repo !== (await registered()))
            throw Error("mcp_project_required");
        }
        current();
        const started = deps.startProbe({
          ...(repo ? { repo } : {}),
          version,
          id,
        });
        flight = { projectId: repo ? projectId : undefined, ticket: started };
        void started.closed.then(() => {
          if (flight?.ticket === started) flight = undefined;
        });
        const report = visibleReport(await started.result);
        current();
        if (repo !== undefined && repo !== (await registered()))
          throw Error("mcp_project_required");
        current();
        if (
          report.status === "available" &&
          report.cleanup !==
            (state.transport === "stdio"
              ? "processGroupReclaimed"
              : "transportClosed")
        )
          throw Error("invalid_data_reply");
        return report;
      } finally {
        if (checking === request) checking = undefined;
      }
    },
  };
  return {
    routes,
    cancel,
    startPluginLogin(
      version: string,
      server: string,
      pluginId: string,
      google?: GoogleClientInput,
      githubAttemptId?: string,
    ) {
      const id = name(pluginId, 96);
      return loginServer(
        version,
        server,
        id,
        "plugin:" + id,
        google,
        githubAttemptId,
      );
    },
    startExternalPluginLogin(
      version: string,
      server: string,
      pluginId: string,
    ) {
      const id = name(pluginId, 96);
      return loginServer(version, server, id, "external-plugin:" + id);
    },
  };
}
