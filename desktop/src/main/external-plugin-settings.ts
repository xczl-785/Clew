import { randomUUID } from "node:crypto";
import { visibleMcpProbeTools } from "./mcp-settings.ts";
import type {
  ExternalInstallPreview,
  ExternalPackage,
  ExternalProbe,
  ExternalSource,
  ExternalUpdateStatus,
  PluginCatalogSnapshot,
  PluginImportPreview,
  PluginPortableFacts,
  PluginPortableDetail,
  PluginPortablePrerequisite,
  PluginSettings,
} from "../shared.ts";

import type { ProtectedKeyInput } from "./credential-input.ts";

type Obj = Record<string, unknown>;
type Host = {
  checkRepo: (id: string) => Promise<string>;
  owner: () => unknown;
  query: (body: Obj) => Promise<unknown>;
  protectedInput: () => Pick<
    ProtectedKeyInput,
    "mount" | "consume" | "complete"
  >;
  oauth: (
    version: string,
    serverId: string,
    pluginId: string,
  ) => Promise<unknown>;
  cancelOAuth: (
    project: undefined,
    version: string,
    serverId: string,
  ) => Promise<void>;
  snapshot: (response: unknown) => PluginSettings;
  selectDirectory: (owner: unknown) => Promise<string | null>;
  readPortable: (owner: unknown) => Promise<string | null>;
  savePortable: (owner: unknown, content: string) => Promise<boolean>;
  confirm: (
    owner: unknown,
    action: "install" | "import" | "tools" | "stdio",
    detail: string,
  ) => Promise<boolean>;
};
const invalid = () => Error("invalid_plugin_request");
const bad = () => Error("invalid_data_reply");
export const MAX_PORTABLE_BYTES = 32 * 1024;
const MAX_ENTRIES = 64;
export function extObject(value: unknown): Obj {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw invalid();
  return value as Obj;
}
function text(value: unknown, max: number) {
  if (
    typeof value !== "string" ||
    !value ||
    value.length > max ||
    /[\p{Cc}\p{Cf}]/u.test(value)
  )
    throw invalid();
  return value;
}
function copy(value: unknown, max: number) {
  if (typeof value !== "string" || value.length > max) throw invalid();
  return value.replace(/[\p{Cc}\p{Cf}]/gu, " ").trim();
}
function list<T>(
  value: unknown,
  max: number | null,
  parse: (value: unknown) => T,
): T[] {
  if (!Array.isArray(value) || (max !== null && value.length > max))
    throw invalid();
  return value.map(parse);
}
function unique<T>(value: T[], key: (item: T) => string) {
  if (new Set(value.map(key)).size !== value.length) throw invalid();
  return value;
}
function enumValue<const T extends string>(
  value: unknown,
  allowed: readonly T[],
): T {
  const out = allowed.find((entry) => entry === value);
  if (!out) throw invalid();
  return out;
}
function extId(value: unknown) {
  const id = text(value, 96);
  if (!/^[a-z0-9][a-z0-9_.-]*$/i.test(id)) throw invalid();
  return id;
}
function toolName(value: unknown) {
  const name = text(value, 128);
  if (!/^[A-Za-z0-9_.-]+$/.test(name)) throw invalid();
  return name;
}
function cleanHttps(value: unknown, hosts?: string[], allowQuery = false) {
  try {
    const raw = text(value, allowQuery ? 4096 : 2048);
    const u = new URL(raw);
    const authority = raw.split("://", 2)[1]?.split(/[/?#]/, 1)[0];
    if (
      u.protocol !== "https:" ||
      u.username ||
      u.password ||
      (allowQuery ? authority?.includes("@") : u.search) ||
      (!allowQuery && u.hash) ||
      (hosts && (u.port || !hosts.includes(u.hostname)))
    )
      throw invalid();
    return allowQuery ? raw : u.href;
  } catch {
    throw invalid();
  }
}
function repository(value: unknown) {
  return cleanHttps(value, ["github.com"]);
}
function hex(value: unknown, lengths: readonly number[]) {
  const lock = text(value, 64);
  if (!lengths.includes(lock.length) || !/^[a-f0-9]+$/i.test(lock))
    throw invalid();
  return lock;
}
function subdirectory(value: unknown) {
  // Rust validates traversal and resolves paths against the pinned package root.
  return text(value, 1024);
}
function source(value: unknown): ExternalSource {
  const row = extObject(value);
  if (row.kind === "local")
    return {
      kind: "local",
      ...(row.path ? { path: text(row.path, 4096) } : {}),
    };
  if (row.kind !== "github") throw invalid();
  return {
    kind: "github",
    repository: repository(row.repository),
    commit: hex(row.commit, [40]),
    ...(row.reference == null ? {} : { reference: text(row.reference, 256) }),
    ...(row.subdirectory == null
      ? {}
      : { subdirectory: subdirectory(row.subdirectory) }),
  };
}

function visibleEnvLiterals(input: unknown): Record<string, string> {
  if (input == null) return {};
  return Object.fromEntries(
    Object.entries(extObject(input)).map(([name, value]) => {
      if (
        !/^[A-Za-z_][A-Za-z0-9_]{0,127}$/.test(name) ||
        typeof value !== "string" ||
        value.length > 4096
      )
        throw invalid();
      return [name, value];
    }),
  );
}

export function visibleExternalPackage(
  value: unknown,
  envelope = false,
): ExternalPackage {
  const row = extObject(value);
  const id = extId(row.id);
  return {
    id,
    name: row.name ? copy(row.name, 128) || id : id,
    ...(row.description ? { description: copy(row.description, 1024) } : {}),
    ...(row.version ? { version: copy(row.version, 80) } : {}),
    ...(envelope &&
    row.cleanupPending === true &&
    row.installed === false &&
    !row.origin
      ? {}
      : {
          source: source(envelope ? row.origin : row.source),
          digest: hex(row.digest, [64]),
        }),
    ...(typeof row.packageReady === "boolean"
      ? { packageReady: row.packageReady }
      : {}),
    ...(envelope && row.installed === true && row.recoveryDigest != null
      ? { recoveryDigest: hex(row.recoveryDigest, [64]) }
      : {}),
    services: unique(
      list(row.services, null, (item) => {
        const svc = extObject(item);
        const transport = text(svc.transport, 40);
        const supported =
          transport === "streamable_http" || transport === "streamable-http";
        const blockedReason = svc.blockedReason
          ? text(svc.blockedReason, 128)
          : !supported &&
              !(transport === "stdio" && (svc.launch || svc.launchUnavailable))
            ? "unsupported_transport"
            : undefined;
        const envLiterals =
          transport === "stdio" && svc.launch && !blockedReason
            ? visibleEnvLiterals(extObject(svc.launch).envLiterals)
            : {};
        return {
          id: extId(svc.id),
          transport: supported ? "streamable_http" : transport,
          // Never pass raw local command/args, arbitrary headers or credentials.
          ...(svc.endpoint && supported && !blockedReason
            ? { endpoint: cleanHttps(svc.endpoint) }
            : {}),
          auth: enumValue(svc.auth, [
            "discover_at_connection",
            "not_applicable",
          ]),
          ...(blockedReason ? { blockedReason } : {}),
          ...(Object.keys(envLiterals).length ? { envLiterals } : {}),
          ...(svc.status ? { status: text(svc.status, 64) } : {}),
          ...(typeof svc.hasCredential === "boolean"
            ? { hasCredential: svc.hasCredential }
            : {}),
          ...(svc.authMode == null
            ? {}
            : {
                authMode: enumValue(svc.authMode, ["none", "bearer", "oauth"]),
              }),
          ...(svc.authorization == null
            ? {}
            : {
                authorization: enumValue(svc.authorization, [
                  "signedOut",
                  "authorized",
                  "expired",
                  "unavailable",
                ]),
              }),
          ...(svc.desiredTools == null
            ? {}
            : {
                desiredTools: unique(
                  list(svc.desiredTools, null, toolName),
                  (tool) => tool,
                ),
              }),
          enabledTools:
            svc.enabledTools == null
              ? []
              : unique(list(svc.enabledTools, null, toolName), (tool) => tool),
          ...(svc.deniedTools == null
            ? {}
            : {
                deniedTools: unique(
                  list(svc.deniedTools, null, toolName),
                  (tool) => tool,
                ),
              }),
          ...(svc.desiredDeniedTools == null
            ? {}
            : {
                desiredDeniedTools: unique(
                  list(svc.desiredDeniedTools, null, toolName),
                  (tool) => tool,
                ),
              }),
        };
      }),
      (svc) => svc.id,
    ),
    skills: unique(
      list(row.skills, MAX_ENTRIES, (item) => {
        const skill = extObject(item);
        return {
          name: text(skill.name, 128),
          ...(skill.description
            ? { description: copy(skill.description, 1024) }
            : {}),
        };
      }),
      (skill) => skill.name,
    ),
  };
}
function portableFacts(value: unknown, id: string): PluginPortableFacts {
  const row = extObject(value);
  if (row.id !== id || typeof row.enabled !== "boolean") throw invalid();
  if (row.kind === "builtin") {
    const options = extObject(row.options ?? {});
    const facts: PluginPortableFacts = { enabled: row.enabled, options: {} };
    for (const key of [
      "readonly",
      "drive",
      "gmail",
      "drive_write",
      "gmail_write",
    ] as const) {
      if (options[key] === undefined) continue;
      if (typeof options[key] !== "boolean") throw invalid();
      facts.options![key] = options[key];
    }
    if (options.toolsets !== undefined)
      facts.options!.toolsets = list(options.toolsets, 3, (value) =>
        enumValue(value, ["repos", "issues", "pull_requests"]),
      );
    return facts;
  }
  if (row.kind !== "external") throw invalid();
  const origin = extObject(row.source);
  const digest = hex(origin.digest, [64]);
  return {
    enabled: row.enabled,
    source:
      origin.kind === "local"
        ? { kind: "local", digest }
        : origin.kind === "github"
          ? {
              kind: "github",
              repository: repository(origin.repository),
              commit: hex(origin.commit, [40]),
              ...(origin.reference == null
                ? {}
                : { reference: text(origin.reference, 256) }),
              ...(origin.subdirectory == null
                ? {}
                : { subdirectory: subdirectory(origin.subdirectory) }),
              digest,
            }
          : (() => {
              throw invalid();
            })(),
    tools: unique(
      list(row.tools, null, (value) => {
        const tool = extObject(value);
        if (tool.enabledTools == null && tool.deniedTools == null)
          throw invalid();
        return {
          serverId: extId(tool.serverId),
          enabledTools: unique(
            list(tool.enabledTools ?? [], null, toolName),
            (name) => name,
          ),
          ...(tool.deniedTools == null
            ? {}
            : {
                deniedTools: unique(
                  list(tool.deniedTools, null, toolName),
                  (name) => name,
                ),
              }),
        };
      }),
      (service) => service.serverId,
    ),
  };
}

const detailFields = [
  "enabled",
  "drive",
  "gmail",
  "drive_write",
  "gmail_write",
  "readonly",
  "toolsets",
  "wanted_tools",
  "local_tools",
  "wanted_denied_tools",
  "local_denied_tools",
  "builtin_tools",
] as const;
const prerequisiteKinds = [
  "package_required",
  "local_tool_confirmation",
  "workspace_check_required",
  "drive_write_scope_required",
  "gmail_write_scope_required",
  "credentials_required",
  "oauth_required",
] as const;
function portableDetail(value: unknown): PluginPortableDetail {
  const row = extObject(value);
  const field = enumValue(row.field, detailFields);
  const isTools =
    field === "wanted_tools" ||
    field === "local_tools" ||
    field === "wanted_denied_tools" ||
    field === "local_denied_tools" ||
    field === "builtin_tools";
  if (!isTools && row.serverId != null) throw invalid();
  const read = (input: unknown): PluginPortableDetail["before"] => {
    if (input === null) return null;
    if (field === "toolsets") {
      return unique(
        list(input, 3, (part) =>
          enumValue(part, ["repos", "issues", "pull_requests"]),
        ),
        String,
      );
    }
    if (isTools) return unique(list(input, null, toolName), String);
    if (typeof input === "boolean") return input;
    throw invalid();
  };
  return {
    field,
    ...(isTools ? { serverId: extId(row.serverId) } : {}),
    before: read(row.before),
    after: read(row.after),
  };
}
function portablePrerequisite(value: unknown): PluginPortablePrerequisite {
  return enumValue(value, prerequisiteKinds);
}

type InstallArgs = {
  source:
    | { kind: "local"; path: string; subdirectory?: string }
    | {
        kind: "github";
        repository: string;
        reference?: string;
        subdirectory?: string;
      };
  expectedId: string;
  expectedDigest: string;
  trackedReference?: string;
};
type Review =
  | {
      kind: "registry";
      entries: {
        id: string;
        name: string;
        source: Extract<InstallArgs["source"], { kind: "github" }>;
      }[];
    }
  | { kind: "install"; args: InstallArgs; title: string }
  | { kind: "import"; content: string; applicable: number };

const UPDATE_COOLDOWN_MS = 12 * 60 * 60 * 1000;

export function createExternalPluginHandlers(
  host: Host,
  now: () => number = Date.now,
) {
  // Local to this app run; checking must not persist plugin configuration.
  const checks = new Map<
    string,
    {
      key: string;
      at: number;
      result?: ExternalUpdateStatus;
    }
  >();
  let updatePoll:
    | {
        owner: unknown;
        version: string;
        pending: Promise<ExternalUpdateStatus[]>;
      }
    | undefined;
  let current:
    | {
        id: string;
        owner: unknown;
        version: string;
        review: Review;
      }
    | undefined;
  let busy = false;
  const ownerIs = (owner: unknown) => {
    if (owner !== host.owner()) throw Error("confirmation_cancelled");
  };
  const run = async <T>(callback: (owner: unknown) => Promise<T>) => {
    if (busy) throw Error("plugin_review_in_progress");
    busy = true;
    try {
      return await callback(host.owner());
    } finally {
      busy = false;
    }
  };
  function retain(owner: unknown, version: string, review: Review) {
    ownerIs(owner);
    current = { id: randomUUID(), owner, version, review };
    return current.id;
  }
  function exact(owner: unknown, ticket: unknown) {
    if (!current || current.owner !== owner || current.id !== ticket)
      throw Error("plugin_review_expired");
    return current;
  }
  function parsed<T>(fn: () => T): T {
    try {
      return fn();
    } catch {
      throw bad();
    }
  }
  function versioned(raw: unknown, version: string) {
    const result = extObject(raw);
    if (result.version !== version) throw bad();
    return result;
  }
  async function preview(
    owner: unknown,
    version: string,
    input: InstallArgs["source"],
    trackedReference?: string,
  ): Promise<ExternalInstallPreview> {
    const result = await host.query({
      op: "pluginsExternalPreview",
      version,
      source: input,
    });
    const inspected = parsed(() => extObject(result));
    const reviewedVersion = parsed(() => text(inspected.version, 256));
    const pkg = parsed(() => visibleExternalPackage(inspected.package));
    if (!pkg.source || !pkg.digest) throw bad();
    let pinned: InstallArgs["source"];
    if (pkg.source.kind === "local") {
      if (input.kind !== "local" || !pkg.source.path) throw bad();
      pinned = input.subdirectory
        ? input
        : { kind: "local", path: pkg.source.path };
    } else {
      if (input.kind !== "github") throw bad();
      pinned = {
        kind: "github",
        repository: pkg.source.repository,
        reference: pkg.source.commit,
        ...(pkg.source.subdirectory == null
          ? {}
          : { subdirectory: pkg.source.subdirectory }),
      };
    }
    return {
      kind: "package",
      package: pkg,
      ticket: retain(owner, reviewedVersion, {
        kind: "install",
        args: {
          source: pinned,
          expectedId: pkg.id,
          expectedDigest: pkg.digest,
          ...(pkg.source.kind === "github" &&
          (trackedReference ?? pkg.source.reference) != null
            ? { trackedReference: trackedReference ?? pkg.source.reference }
            : {}),
        },
        title: [
          pkg.name,
          pkg.source.kind === "github"
            ? pkg.source.repository +
              " @ " +
              pkg.source.commit +
              (pkg.source.subdirectory ? " / " + pkg.source.subdirectory : "")
            : pkg.source.path,
          pkg.digest,
        ]
          .filter(Boolean)
          .join("\n"),
      }),
    };
  }
  async function checkExternalUpdates(
    owner: unknown,
    version: string,
  ): Promise<ExternalUpdateStatus[]> {
    const snapshot = host.snapshot(await host.query({ op: "pluginsSettings" }));
    ownerIs(owner);
    if (snapshot.version !== version) return [];

    const installed = snapshot.items.flatMap((item) => {
      const source = item.external?.source;
      if (
        !item.installed ||
        item.cleanupPending ||
        item.external?.packageReady === false ||
        source?.kind !== "github" ||
        (source.reference && /^[a-f0-9]{40}$/i.test(source.reference))
      )
        return [];
      return [
        {
          id: item.id,
          key: JSON.stringify([
            source.repository,
            source.reference,
            source.subdirectory,
          ]),
          commit: source.commit,
        },
      ];
    });
    const alive = new Set(installed.map(({ id }) => id));
    for (const id of checks.keys()) if (!alive.has(id)) checks.delete(id);

    const time = now();
    const due = installed.filter(({ id, key }) => {
      const cached = checks.get(id);
      return (
        !cached || cached.key !== key || time - cached.at >= UPDATE_COOLDOWN_MS
      );
    });
    for (const { id, key } of due) checks.set(id, { key, at: time });
    if (due.length) {
      try {
        const raw = await host.query({
          op: "pluginsExternalUpdateStatus",
          version,
          pluginIds: due.map(({ id }) => id),
        });
        ownerIs(owner);
        const results = parsed(() =>
          unique(
            list(versioned(raw, version).items, due.length, (value) => {
              const result = extObject(value);
              return {
                id: extId(result.id),
                commit: hex(result.commit, [40]),
                status: enumValue(result.status, [
                  "available",
                  "current",
                  "pinned",
                ]),
              };
            }),
            ({ id }) => id,
          ),
        );
        const dueIds = new Set(due.map(({ id }) => id));
        if (results.some(({ id }) => !dueIds.has(id))) throw bad();
        for (const result of results) checks.get(result.id)!.result = result;
      } catch {
        // Offline, rate-limited or missing auth: no banner and no retry storm.
      }
    }
    ownerIs(owner);
    return installed.flatMap(({ id, commit }) => {
      const result = checks.get(id)?.result;
      if (!result) return [];
      const status =
        result.status === "pinned"
          ? "pinned"
          : result.commit === commit
            ? "current"
            : "available";
      return [{ ...result, status }];
    });
  }
  const credentialScope = (
    version: string,
    pluginId: string,
    serverId: string,
  ) =>
    JSON.stringify(["external_plugin_credential", version, pluginId, serverId]);
  async function launchScope(
    owner: unknown,
    project: unknown,
    version: string,
    pluginId: string,
    serverId: string,
    policy?: { enabledTools: string[] } | { deniedTools: string[] },
  ) {
    if (project === undefined && !policy) return undefined;
    const raw = extObject(await host.query({ op: "pluginsSettings" }));
    ownerIs(owner);
    const snapshot = host.snapshot(raw);
    if (snapshot.version !== version) throw Error("version_conflict");
    const plugin = snapshot.items.find(
      (item) => item.id === pluginId && item.installed && item.enabled,
    );
    const service = plugin?.external?.services.find(
      (item) => item.id === serverId && !item.blockedReason,
    );
    if (!service) throw invalid();
    if (service.transport !== "stdio") return undefined;
    if (project === undefined) throw Error("mcp_project_required");
    function readLaunch(snapshot: Obj) {
      const item = list(snapshot.items, null, extObject).find(
        (row) => row.id === pluginId,
      );
      const entry = list(item?.services, null, extObject).find(
        (row) => row.id === serverId,
      );
      if (entry?.launchUnavailable === "mcp_runner_unavailable")
        throw Error("mcp_runner_unavailable");
      if (entry?.launchUnavailable === "plugin_unsafe_path")
        throw Error("plugin_unsafe_path");
      return extObject(entry?.launch);
    }
    const launch = readLaunch(raw);
    const id = text(project, 256);
    const repo = await host.checkRepo(id);
    ownerIs(owner);
    const detail = [
      pluginId + " / " + serverId,
      "项目 " + JSON.stringify(repo),
      "程序 " + JSON.stringify(launch.command),
      "参数 " + JSON.stringify(launch.args),
      "工作目录 " + JSON.stringify(launch.cwd ?? repo),
      "环境变量名 " + JSON.stringify(launch.envVars),
      ...(Object.keys(visibleEnvLiterals(launch.envLiterals)).length
        ? ["环境常量 " + JSON.stringify(visibleEnvLiterals(launch.envLiterals))]
        : []),
      policy
        ? ("deniedTools" in policy
            ? "默认准入发现并验证通过的工具。" +
              (policy.deniedTools.length
                ? "排除：" + policy.deniedTools.join(", ") + "。"
                : "")
            : "授权工具 " + policy.enabledTools.join(", ") + "。") +
          "保存后，其他项目的后续会话也可按权限启动该服务。"
        : "仅检查服务和工具列表。",
    ].join("\n");
    if (!(await host.confirm(owner, "stdio", detail)))
      throw Error("confirmation_cancelled");
    ownerIs(owner);
    if ((await host.checkRepo(id)) !== repo)
      throw Error("mcp_project_required");
    ownerIs(owner);
    const currentSnapshot = extObject(
      await host.query({ op: "pluginsSettings" }),
    );
    ownerIs(owner);
    if (currentSnapshot.version !== version) throw Error("version_conflict");
    if (JSON.stringify(readLaunch(currentSnapshot)) !== JSON.stringify(launch))
      throw Error("plugin_launch_changed");
    return repo;
  }
  async function ownedService(
    owner: unknown,
    version: string,
    pluginId: string,
    serverId: string,
  ) {
    const snapshot = host.snapshot(await host.query({ op: "pluginsSettings" }));
    ownerIs(owner);
    if (snapshot.version !== version) throw Error("version_conflict");
    const plugin = snapshot.items.find(
      (item) => item.id === pluginId && item.installed && item.enabled,
    );
    const service = plugin?.external?.services.find(
      (item) => item.id === serverId && !item.blockedReason,
    );
    if (!service) throw invalid();
    return service;
  }
  let oauth:
    | {
        id: string;
        owner: unknown;
        serverId: string;
        version?: string;
        cancelled: boolean;
      }
    | undefined;
  function catalogSnapshot(value: unknown): PluginCatalogSnapshot {
    const row = extObject(value);
    return {
      version: text(row.version, 256),
      catalogs: unique(
        list(row.catalogs, 100, (data) => {
          const catalog = extObject(data);
          return {
            id: extId(catalog.id),
            name: copy(catalog.name, 128),
            ...(catalog.diagnostics == null
              ? {}
              : {
                  diagnostics: list(catalog.diagnostics, 512, (v) =>
                    text(v, 256),
                  ),
                }),
            entries: unique(
              list(catalog.entries, 1000, (data) => {
                const entry = extObject(data);
                return {
                  id: extId(entry.id),
                  name: copy(entry.name ?? entry.id, 128),
                  ...(entry.description == null
                    ? {}
                    : { description: copy(entry.description, 1024) }),
                };
              }),
              (entry) => entry.id,
            ),
          };
        }),
        (catalog) => catalog.id,
      ),
    };
  }
  async function catalogRequest(owner: unknown, request: Obj) {
    const raw = await host.query(request);
    ownerIs(owner);
    return parsed(() => catalogSnapshot(raw));
  }
  return {
    pluginsCatalogList(...extra: unknown[]) {
      if (extra.length) throw invalid();
      return catalogRequest(host.owner(), { op: "pluginsCatalogList" });
    },
    pluginsCatalogAdd(
      revision: unknown,
      rawKind: unknown,
      url?: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256);
        const kind = enumValue(rawKind, ["github", "local", "https"]);
        let input: Obj;
        if (kind === "local") {
          if (url !== undefined) throw invalid();
          const path = await host.selectDirectory(owner);
          if (!path) return null;
          input = { kind, path };
        } else {
          input =
            kind === "github"
              ? { kind, repository: repository(url) }
              : { kind, url: cleanHttps(url, undefined, true) };
        }
        ownerIs(owner);
        return catalogRequest(owner, {
          op: "pluginsCatalogAdd",
          version,
          source: input,
        });
      });
    },
    pluginsCatalogRefresh(revision: unknown, id: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      return run((owner) =>
        catalogRequest(owner, {
          op: "pluginsCatalogRefresh",
          version: text(revision, 256),
          catalogId: extId(id),
        }),
      );
    },
    pluginsCatalogRemove(revision: unknown, id: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      return run((owner) =>
        catalogRequest(owner, {
          op: "pluginsCatalogRemove",
          version: text(revision, 256),
          catalogId: extId(id),
        }),
      );
    },
    pluginsCatalogSelect(
      revision: unknown,
      id: unknown,
      entry: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        current = undefined;
        const version = text(revision, 256);
        const value = await host.query({
          op: "pluginsCatalogSelect",
          version,
          catalogId: extId(id),
          entryId: extId(entry),
        });
        ownerIs(owner);
        const raw = extObject(versioned(value, version).source);
        const input: InstallArgs["source"] =
          raw.kind === "local"
            ? {
                kind: "local",
                path: text(raw.path, 4096),
                ...(raw.subdirectory == null
                  ? {}
                  : { subdirectory: subdirectory(raw.subdirectory) }),
              }
            : raw.kind === "github"
              ? {
                  kind: "github",
                  repository: repository(raw.repository),
                  ...(raw.reference == null
                    ? {}
                    : { reference: text(raw.reference, 256) }),
                  ...(raw.subdirectory == null
                    ? {}
                    : { subdirectory: subdirectory(raw.subdirectory) }),
                }
              : (() => {
                  throw bad();
                })();
        return preview(owner, version, input);
      });
    },
    async pluginsExternalUpdateStatus(revision: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      const version = text(revision, 256);
      const owner = host.owner();
      while (updatePoll) {
        if (updatePoll.owner === owner && updatePoll.version === version)
          return updatePoll.pending;
        await updatePoll.pending.catch(() => []);
        ownerIs(owner);
      }
      const pending = checkExternalUpdates(owner, version);
      updatePoll = { owner, version, pending };
      try {
        return await pending;
      } finally {
        if (updatePoll?.pending === pending) updatePoll = undefined;
      }
    },
    pluginsExternalPreview(
      _project: unknown,
      revision: unknown,
      kind: unknown,
      url?: unknown,
      reference?: unknown,
      rawSubdirectory?: unknown,
      rawTrackedReference?: unknown,
      ...extra: unknown[]
    ) {
      if (
        extra.length ||
        (kind !== "github" &&
          (reference !== undefined ||
            rawSubdirectory !== undefined ||
            rawTrackedReference !== undefined))
      )
        throw invalid();
      return run(async (owner) => {
        current = undefined;
        const version = text(revision, 256);
        if (kind === "local") {
          if (url !== undefined) throw invalid();
          const path = await host.selectDirectory(owner);
          if (!path) return null;
          ownerIs(owner);
          return preview(owner, version, { kind, path });
        }
        if (kind !== "github" && kind !== "registry") throw invalid();
        ownerIs(owner);
        if (kind === "github")
          return preview(
            owner,
            version,
            {
              kind,
              repository: repository(url),
              ...(reference === undefined
                ? {}
                : { reference: text(reference, 256) }),
              ...(rawSubdirectory === undefined
                ? {}
                : { subdirectory: subdirectory(rawSubdirectory) }),
            },
            rawTrackedReference === undefined
              ? undefined
              : text(rawTrackedReference, 256),
          );
        const index = cleanHttps(url, [
          "github.com",
          "raw.githubusercontent.com",
        ]);
        const raw = await host.query({
          op: "pluginsExternalRegistry",
          url: index,
        });
        const entries = parsed(() =>
          unique(
            list(extObject(raw).entries, MAX_ENTRIES, (value) => {
              const entry = extObject(value);
              const id = extId(entry.id);
              return {
                id,
                name: entry.name ? copy(entry.name, 128) || id : id,
                source: {
                  kind: "github" as const,
                  repository: repository(entry.repository),
                  ...(entry.reference
                    ? { reference: text(entry.reference, 256) }
                    : {}),
                },
              };
            }),
            (entry) => entry.id,
          ),
        );
        return {
          kind: "registry" as const,
          ticket: retain(owner, version, { kind: "registry", entries }),
          entries: entries.map(({ id, name }) => ({ id, name })),
          ...(extObject(raw).diagnostics == null
            ? {}
            : {
                diagnostics: list(
                  extObject(raw).diagnostics,
                  MAX_ENTRIES,
                  (v) => text(v, 256),
                ),
              }),
        };
      });
    },
    pluginsExternalChoose(
      _project: unknown,
      ticket: unknown,
      entry: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        ownerIs(owner);
        const staged = exact(owner, ticket);
        if (staged.review.kind !== "registry") throw invalid();
        const picked = staged.review.entries.find((it) => it.id === entry);
        if (!picked) throw invalid();
        return preview(owner, staged.version, picked.source);
      });
    },
    pluginsExternalInstall(
      _project: unknown,
      ticket: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const staged = exact(owner, ticket);
        if (staged.review.kind !== "install") throw invalid();
        ownerIs(owner);
        if (!(await host.confirm(owner, "install", staged.review.title)))
          return null;
        ownerIs(owner);
        current = undefined;
        const result = host.snapshot(
          await host.query({
            op: "pluginsExternalInstall",
            version: staged.version,
            ...staged.review.args,
          }),
        );
        ownerIs(owner);
        return result;
      });
    },
    pluginsExternalAuth(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      rawAction: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256),
          pluginId = extId(rawId),
          serverId = extId(rawServer);
        const action = enumValue(rawAction, [
          "oauth_disconnect",
          "bearer_save",
          "clear",
        ]);
        const service = await ownedService(owner, version, pluginId, serverId);
        if (action === "oauth_disconnect" && service.authMode !== "oauth")
          throw invalid();
        const request: Obj = {
          op: "pluginsExternalAuth",
          version,
          pluginId,
          serverId,
          action,
        };
        if (action !== "bearer_save") {
          const result = host.snapshot(await host.query(request));
          ownerIs(owner);
          return result;
        }
        const scope = credentialScope(version, pluginId, serverId);
        const input = host.protectedInput();
        let saved = false;
        try {
          request.secret = await input.consume(scope);
          ownerIs(owner);
          const result = host.snapshot(await host.query(request));
          saved = true;
          ownerIs(owner);
          return result;
        } finally {
          delete request.secret;
          input.complete(scope, saved);
        }
      });
    },
    async pluginsExternalKeyMount(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      field: unknown,
      bounds: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = host.owner(),
        version = text(revision, 256),
        pluginId = extId(rawId),
        serverId = extId(rawServer);
      await ownedService(owner, version, pluginId, serverId);
      return host
        .protectedInput()
        .mount(
          credentialScope(version, pluginId, serverId),
          field,
          bounds,
          "bearer",
        );
    },
    pluginsExternalOAuthStart(
      _project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      rawAttempt: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const attempt = text(rawAttempt, 80);
      if (oauth || !/^[A-Za-z0-9-]+$/.test(attempt)) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256),
          pluginId = extId(rawId),
          serverId = extId(rawServer);
        const ticket: NonNullable<typeof oauth> = {
          id: attempt,
          owner,
          serverId,
          cancelled: false,
        };
        oauth = ticket;
        try {
          const service = await ownedService(
            owner,
            version,
            pluginId,
            serverId,
          );
          if (service.authorization === "authorized") throw invalid();
          if (ticket.cancelled) throw Error("oauth_cancelled");
          const prepared = host.snapshot(
            await host.query({
              op: "pluginsExternalAuth",
              version,
              pluginId,
              serverId,
              action: "oauth_prepare",
            }),
          );
          ownerIs(owner);
          if (ticket.cancelled) throw Error("oauth_cancelled");
          ticket.version = prepared.version;
          await host.oauth(prepared.version, serverId, pluginId);
          ownerIs(owner);
          if (ticket.cancelled) throw Error("oauth_cancelled");
          return host.snapshot(await host.query({ op: "pluginsSettings" }));
        } finally {
          if (oauth === ticket) oauth = undefined;
        }
      });
    },
    async pluginsExternalOAuthCancel(rawAttempt: unknown, ...extra: unknown[]) {
      if (extra.length) throw invalid();
      const ticket = oauth;
      if (!ticket || ticket.id !== rawAttempt || ticket.owner !== host.owner())
        return;
      ticket.cancelled = true;
      if (ticket.version)
        await host.cancelOAuth(undefined, ticket.version, ticket.serverId);
    },
    pluginsExternalProbe(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner): Promise<ExternalProbe> => {
        const version = text(revision, 256);
        ownerIs(owner);
        const repo = await launchScope(
          owner,
          project,
          version,
          extId(rawId),
          extId(rawServer),
        );
        const raw = await host.query({
          op: "pluginsExternalProbe",
          ...(repo ? { repo } : {}),
          version,
          pluginId: extId(rawId),
          serverId: extId(rawServer),
        });
        ownerIs(owner);
        return parsed(() => {
          const row = versioned(raw, version);
          return {
            status: text(row.status, 64),
            ...(row.diagnostic ? { diagnostic: text(row.diagnostic, 96) } : {}),
            tools: unique(visibleMcpProbeTools(row.tools), (tool) => tool.name),
          };
        });
      });
    },
    pluginsExternalSetTools(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      rawTools: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const policy = (() => {
        if (Array.isArray(rawTools))
          return {
            enabledTools: unique(
              list(rawTools, null, toolName),
              (tool) => tool,
            ),
          };
        const raw = extObject(rawTools);
        if (Object.keys(raw).length !== 1 || !Object.hasOwn(raw, "deniedTools"))
          throw invalid();
        return {
          deniedTools: unique(
            list(raw.deniedTools, null, toolName),
            (tool) => tool,
          ),
        };
      })();
      return run(async (owner) => {
        const version = text(revision, 256);
        const pluginId = extId(rawId);
        const serverId = extId(rawServer);
        ownerIs(owner);
        const repo =
          policy.deniedTools !== undefined || policy.enabledTools.length
            ? await launchScope(
                owner,
                project,
                version,
                pluginId,
                serverId,
                policy,
              )
            : undefined;
        if (
          !repo &&
          !(await host.confirm(
            owner,
            "tools",
            policy.deniedTools !== undefined
              ? serverId +
                  ": " +
                  (policy.deniedTools.length
                    ? "排除 " + policy.deniedTools.join(", ")
                    : "默认使用可用工具")
              : policy.enabledTools.length
                ? serverId + ": " + policy.enabledTools.join(", ")
                : serverId,
          ))
        )
          throw Error("confirmation_cancelled");
        ownerIs(owner);
        const result = host.snapshot(
          await host.query({
            op: "pluginsExternalSetTools",
            ...(repo ? { repo } : {}),
            version,
            pluginId,
            serverId,
            ...policy,
          }),
        );
        ownerIs(owner);
        return result;
      });
    },
    pluginsPortableExport(
      _project: unknown,
      revision: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256);
        const raw = await host.query({
          op: "pluginsPortableExport",
          version,
        });
        ownerIs(owner);
        const content = parsed(() => versioned(raw, version).content);
        if (
          typeof content !== "string" ||
          Buffer.byteLength(content) > MAX_PORTABLE_BYTES
        )
          throw bad();
        const saved = await host.savePortable(owner, content);
        ownerIs(owner);
        return saved;
      });
    },
    pluginsPortablePreview(
      _project: unknown,
      revision: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner): Promise<PluginImportPreview | null> => {
        current = undefined;
        const version = text(revision, 256);
        const content = await host.readPortable(owner);
        if (content === null) return null;
        if (Buffer.byteLength(content) > MAX_PORTABLE_BYTES)
          throw Error("plugin_import_too_large");
        ownerIs(owner);
        const raw = await host.query({
          op: "pluginsPortablePreview",
          version,
          content,
        });
        const changes = parsed(() =>
          unique(
            list(versioned(raw, version).changes, null, (item) => {
              const row = extObject(item);
              return {
                id: extId(row.id),
                kind: enumValue(row.kind, [
                  "add",
                  "update",
                  "skip",
                  "conflict",
                  "needs_review_update",
                ]),
                ...(row.reason ? { reason: text(row.reason, 128) } : {}),
                ...(row.desired
                  ? { desired: portableFacts(row.desired, extId(row.id)) }
                  : {}),
                ...(row.previous
                  ? { previous: portableFacts(row.previous, extId(row.id)) }
                  : {}),
                details: unique(
                  list(row.details, null, portableDetail),
                  (detail) => detail.field + ":" + (detail.serverId ?? ""),
                ),
                prerequisites: unique(
                  list(row.prerequisites, 7, portablePrerequisite),
                  String,
                ),
              };
            }),
            (row) => row.id,
          ),
        );
        const applicable = changes.filter(
          (row) => row.kind === "add" || row.kind === "update",
        ).length;
        return {
          ticket: retain(owner, version, {
            kind: "import",
            content,
            applicable,
          }),
          changes,
        };
      });
    },
    pluginsPortableImport(
      _project: unknown,
      ticket: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const staged = exact(owner, ticket);
        if (staged.review.kind !== "import" || !staged.review.applicable)
          throw invalid();
        if (
          !(await host.confirm(
            owner,
            "import",
            String(staged.review.applicable),
          ))
        )
          return null;
        ownerIs(owner);
        current = undefined;
        const result = host.snapshot(
          await host.query({
            op: "pluginsPortableImport",
            version: staged.version,
            content: staged.review.content,
          }),
        );
        ownerIs(owner);
        return result;
      });
    },
  };
}
