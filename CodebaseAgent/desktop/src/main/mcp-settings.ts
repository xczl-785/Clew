import type {
  McpDestination,
  McpEdit,
  McpProbeReport,
  McpSettings,
} from "../shared.ts";
import type { McpProbeFlight } from "./transport.ts";

type Obj = Record<string, unknown>;
type ProbeRequest = { repo: string; version: string; id: string };
type Intent = "check" | "enable";
type Owner = {
  valid(): boolean;
  confirm(intent: Intent, id: string): Promise<boolean>;
};
type Dependencies = {
  owner(): Owner;
  settingsRepo(projectId: unknown): string | undefined;
  checkRepo(projectId: string): Promise<string>;
  query(request: Obj): Promise<unknown>;
  startProbe(request: ProbeRequest): McpProbeFlight;
};

const invalid = () => Error("invalid_mcp_edit");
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
function list<T>(value: unknown, max: number, check: (v: unknown) => T): T[] {
  if (!Array.isArray(value) || value.length > max) throw invalid();
  return Array.from(value, check);
}
function boolean(value: unknown): boolean {
  if (typeof value !== "boolean") throw invalid();
  return value;
}
function tools(value: unknown): string[] {
  return list(value, 32, (entry) => name(entry, 128));
}
function envName(value: unknown): string {
  const entry = literal(value, 128);
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(entry)) throw invalid();
  return entry;
}

function destination(raw: unknown): McpDestination {
  const v = record(raw);
  if (v.transport === "streamable_http") {
    record(v, ["transport", "url"]);
    return { transport: v.transport, url: literal(v.url, 2048) };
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
      record(v, ["action", "id", "destination", "enabledTools"]);
      if (v.destination === undefined && v.enabledTools === undefined)
        throw invalid();
      return {
        action: v.action,
        id,
        destination:
          v.destination === undefined ? undefined : destination(v.destination),
        enabledTools:
          v.enabledTools === undefined ? undefined : tools(v.enabledTools),
      };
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
      servers: list(v.servers, 8, (entry) => {
        const row = record(entry);
        if (row.transport !== "stdio" && row.transport !== "streamable_http")
          throw invalid();
        const out: McpSettings["servers"][number] = {
          id: name(row.id),
          transport: row.transport,
          enabled: boolean(row.enabled),
          enabledTools: tools(row.enabledTools),
        };
        if (row.transport === "streamable_http") {
          const origin = literal(row.httpOrigin, 2048);
          const url = new URL(origin);
          if (
            (url.protocol !== "https:" && url.protocol !== "http:") ||
            url.origin !== origin
          )
            throw invalid();
          out.httpOrigin = origin;
        }
        return out;
      }),
    };
  } catch {
    throw Error("invalid_data_reply");
  }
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
        status !== "cancelled") ||
      (cleanup !== "notStarted" &&
        cleanup !== "processGroupReclaimed" &&
        cleanup !== "transportClosed" &&
        cleanup !== "unconfirmed") ||
      (code !== null &&
        (typeof code !== "string" || !/^Mcp[A-Za-z0-9]{1,80}$/.test(code)))
    )
      throw invalid();
    const visibleTools = list(v.tools, 256, (entry) => {
      const tool = record(entry);
      return {
        name: name(tool.name, 128),
        schemaSupported: boolean(tool.schemaSupported),
      };
    });
    if (
      status === "available"
        ? code !== null ||
          (cleanup !== "processGroupReclaimed" && cleanup !== "transportClosed")
        : visibleTools.length !== 0 || code === null
    )
      throw invalid();
    return { status, code, cleanup, tools: visibleTools };
  } catch {
    throw Error("invalid_data_reply");
  }
}

export function createMcpSettingsHandlers(deps: Dependencies) {
  let checking: { projectId: string; cancelled: boolean } | undefined;
  let flight: { projectId: string; ticket: McpProbeFlight } | undefined;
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
  const snapshot = async (repo: string | undefined) =>
    visibleSnapshot(await deps.query({ op: "mcpSettings", repo }));
  async function saved(repo: string | undefined, version: string, id: string) {
    const state = await snapshot(repo);
    if (state.version !== version) throw Error("version_conflict");
    const selected = state.servers.find((server) => server.id === id);
    if (!selected) throw Error("mcp_server_not_found");
    return selected;
  }

  const routes = {
    mcpSettings: async (projectId: unknown, ...extra: unknown[]) => {
      if (extra.length) throw invalid();
      const owner = deps.owner();
      const data = await snapshot(deps.settingsRepo(projectId));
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
      const repo = deps.settingsRepo(projectId);
      const version = revision(rawVersion);
      const edit = checkedMcpEdit(rawEdit);
      if (edit.action === "setEnabled" && edit.enabled) {
        const state = await saved(repo, version, edit.id);
        assertOwner(owner);
        if (!state.enabled && state.transport === "stdio") {
          if (!state.enabledTools.length) throw Error("mcp_tools_required");
          await ask(owner, "enable", state.id);
        }
      }
      assertOwner(owner);
      // The confirmation authorizes exactly the saved version, not whatever
      // another writer might replace while the dialog is showing.
      return visibleSnapshot(
        await deps.query({ op: "mcpWrite", repo, version, edit }),
      );
    },
    mcpCheck: async (
      rawProject: unknown,
      rawVersion: unknown,
      rawId: unknown,
      ...extra: unknown[]
    ) => {
      if (extra.length) throw invalid();
      if (typeof rawProject !== "string") throw Error("mcp_project_required");
      const projectId = rawProject;
      const version = revision(rawVersion);
      const id = name(rawId);
      const owner = deps.owner();
      if (checking || flight) throw Error("mcp_check_in_progress");
      const request = { projectId, cancelled: false };
      checking = request;
      const current = () => {
        if (request.cancelled) throw Error("confirmation_cancelled");
        assertOwner(owner);
      };
      try {
        const repo = await deps.checkRepo(projectId);
        current();
        const state = await saved(repo, version, id);
        current();
        if (state.transport === "stdio") await ask(owner, "check", state.id);
        if (repo !== (await deps.checkRepo(projectId)))
          throw Error("mcp_project_required");
        current();
        const started = deps.startProbe({ repo, version, id });
        flight = { projectId, ticket: started };
        void started.closed.then(() => {
          if (flight?.ticket === started) flight = undefined;
        });
        const report = visibleReport(await started.result);
        current();
        if (repo !== (await deps.checkRepo(projectId)))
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
  return { routes, cancel };
}
