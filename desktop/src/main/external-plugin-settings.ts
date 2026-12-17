import { randomUUID } from "node:crypto";
import type {
  ExternalInstallPreview,
  ExternalPackage,
  ExternalProbe,
  ExternalSource,
  PluginImportPreview,
  PluginPortableFacts,
  PluginPortableDetail,
  PluginPortablePrerequisite,
  PluginSettings,
} from "../shared.ts";

import type { ProtectedKeyInput } from "./credential-input.ts";

type Obj = Record<string, unknown>;
type Host = {
  owner: () => unknown;
  resolveRepo: (project: unknown) => string | undefined;
  checkRepo: (project: string) => Promise<string>;
  query: (body: Obj) => Promise<unknown>;
  protectedInput: () => Pick<
    ProtectedKeyInput,
    "mount" | "consume" | "complete"
  >;
  oauth: (
    project: string,
    version: string,
    serverId: string,
    pluginId: string,
  ) => Promise<unknown>;
  cancelOAuth: (
    project: string,
    version: string,
    serverId: string,
  ) => Promise<void>;
  snapshot: (response: unknown) => PluginSettings;
  selectDirectory: (owner: unknown) => Promise<string | null>;
  readPortable: (owner: unknown) => Promise<string | null>;
  savePortable: (owner: unknown, content: string) => Promise<boolean>;
  confirm: (
    owner: unknown,
    action: "install" | "import" | "tools",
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
  max: number,
  parse: (value: unknown) => T,
): T[] {
  if (!Array.isArray(value) || value.length > max) throw invalid();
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
function cleanHttps(value: unknown, hosts?: string[]) {
  try {
    const u = new URL(text(value, 2048));
    if (
      u.protocol !== "https:" ||
      u.username ||
      u.password ||
      u.search ||
      u.hash ||
      (hosts && (u.port || !hosts.includes(u.hostname)))
    )
      throw invalid();
    return u.href;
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
  };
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
    services: unique(
      list(row.services, 16, (item) => {
        const svc = extObject(item);
        const transport = text(svc.transport, 40);
        const supported =
          transport === "streamable_http" || transport === "streamable-http";
        const blockedReason = svc.blockedReason
          ? text(svc.blockedReason, 128)
          : !supported
            ? "unsupported_transport"
            : undefined;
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
                  list(svc.desiredTools, 32, toolName),
                  (tool) => tool,
                ),
              }),
          enabledTools:
            svc.enabledTools == null
              ? []
              : unique(list(svc.enabledTools, 32, toolName), (tool) => tool),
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
              digest,
            }
          : (() => {
              throw invalid();
            })(),
    tools: unique(
      list(row.tools, 16, (value) => {
        const tool = extObject(value);
        return {
          serverId: extId(tool.serverId),
          enabledTools: unique(
            list(tool.enabledTools, 32, toolName),
            (name) => name,
          ),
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
    if (isTools) return unique(list(input, 32, toolName), String);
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
    | { kind: "local"; path: string }
    | { kind: "github"; repository: string; reference?: string };
  expectedId: string;
  expectedDigest: string;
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

export function createExternalPluginHandlers(host: Host) {
  let current:
    | {
        id: string;
        owner: unknown;
        repo: string | undefined;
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
  function retain(
    owner: unknown,
    repo: string | undefined,
    version: string,
    review: Review,
  ) {
    ownerIs(owner);
    current = { id: randomUUID(), owner, repo, version, review };
    return current.id;
  }
  function exact(owner: unknown, repo: string | undefined, ticket: unknown) {
    if (
      !current ||
      current.owner !== owner ||
      current.repo !== repo ||
      current.id !== ticket
    )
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
    repo: string | undefined,
    version: string,
    input: InstallArgs["source"],
  ): Promise<ExternalInstallPreview> {
    const result = await host.query({
      op: "pluginsExternalPreview",
      repo,
      version,
      source: input,
    });
    const pkg = parsed(() =>
      visibleExternalPackage(versioned(result, version).package),
    );
    if (!pkg.source || !pkg.digest) throw bad();
    let pinned: InstallArgs["source"];
    if (pkg.source.kind === "local") {
      if (input.kind !== "local" || !pkg.source.path) throw bad();
      pinned = { kind: "local", path: pkg.source.path };
    } else {
      if (input.kind !== "github") throw bad();
      pinned = {
        kind: "github",
        repository: pkg.source.repository,
        reference: pkg.source.commit,
      };
    }
    return {
      kind: "package",
      package: pkg,
      ticket: retain(owner, repo, version, {
        kind: "install",
        args: {
          source: pinned,
          expectedId: pkg.id,
          expectedDigest: pkg.digest,
        },
        title: [
          pkg.name,
          pkg.source.kind === "github"
            ? pkg.source.repository + " @ " + pkg.source.commit
            : pkg.source.path,
          pkg.digest,
        ]
          .filter(Boolean)
          .join("\n"),
      }),
    };
  }
  const credentialScope = (
    repo: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
  ) =>
    JSON.stringify([
      "external_plugin_credential",
      repo ?? null,
      version,
      pluginId,
      serverId,
    ]);
  async function ownedService(
    owner: unknown,
    repo: string | undefined,
    version: string,
    pluginId: string,
    serverId: string,
  ) {
    const snapshot = host.snapshot(
      await host.query({ op: "pluginsSettings", repo }),
    );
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
        project: string;
        serverId: string;
        version?: string;
        cancelled: boolean;
      }
    | undefined;
  return {
    pluginsExternalPreview(
      project: unknown,
      revision: unknown,
      kind: unknown,
      url?: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        current = undefined;
        const version = text(revision, 256);
        if (kind === "local") {
          if (url !== undefined) throw invalid();
          const repo = host.resolveRepo(project);
          const path = await host.selectDirectory(owner);
          if (!path) return null;
          ownerIs(owner);
          return preview(owner, repo, version, { kind, path });
        }
        if (
          typeof project !== "string" ||
          (kind !== "github" && kind !== "registry")
        )
          throw invalid();
        const repo = await host.checkRepo(project);
        ownerIs(owner);
        if (kind === "github")
          return preview(owner, repo, version, {
            kind,
            repository: repository(url),
          });
        const index = cleanHttps(url, [
          "github.com",
          "raw.githubusercontent.com",
        ]);
        const raw = await host.query({
          op: "pluginsExternalRegistry",
          repo,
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
          ticket: retain(owner, repo, version, { kind: "registry", entries }),
          entries: entries.map(({ id, name }) => ({ id, name })),
        };
      });
    },
    pluginsExternalChoose(
      project: unknown,
      ticket: unknown,
      entry: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length || typeof project !== "string") throw invalid();
      return run(async (owner) => {
        const repo = await host.checkRepo(project);
        ownerIs(owner);
        const staged = exact(owner, repo, ticket);
        if (staged.review.kind !== "registry") throw invalid();
        const picked = staged.review.entries.find((it) => it.id === entry);
        if (!picked) throw invalid();
        return preview(owner, repo, staged.version, picked.source);
      });
    },
    pluginsExternalInstall(
      project: unknown,
      ticket: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const staged = exact(owner, host.resolveRepo(project), ticket);
        if (staged.review.kind !== "install") throw invalid();
        if (
          staged.review.args.source.kind === "github" &&
          (typeof project !== "string" ||
            (await host.checkRepo(project)) !== staged.repo)
        )
          throw Error("mcp_project_required");
        ownerIs(owner);
        if (!(await host.confirm(owner, "install", staged.review.title)))
          return null;
        ownerIs(owner);
        current = undefined;
        const result = host.snapshot(
          await host.query({
            op: "pluginsExternalInstall",
            repo: staged.repo,
            version: staged.version,
            ...staged.review.args,
          }),
        );
        ownerIs(owner);
        return result;
      });
    },
    pluginsExternalAuth(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      rawAction: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const repo = host.resolveRepo(project),
          version = text(revision, 256),
          pluginId = extId(rawId),
          serverId = extId(rawServer);
        const action = enumValue(rawAction, [
          "oauth_disconnect",
          "bearer_save",
          "clear",
        ]);
        const service = await ownedService(
          owner,
          repo,
          version,
          pluginId,
          serverId,
        );
        if (action === "oauth_disconnect" && service.authMode !== "oauth")
          throw invalid();
        const request: Obj = {
          op: "pluginsExternalAuth",
          repo,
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
        const scope = credentialScope(repo, version, pluginId, serverId);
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
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      field: unknown,
      bounds: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      const owner = host.owner(),
        repo = host.resolveRepo(project),
        version = text(revision, 256),
        pluginId = extId(rawId),
        serverId = extId(rawServer);
      await ownedService(owner, repo, version, pluginId, serverId);
      return host
        .protectedInput()
        .mount(
          credentialScope(repo, version, pluginId, serverId),
          field,
          bounds,
          "bearer",
        );
    },
    pluginsExternalOAuthStart(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      rawAttempt: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length || typeof project !== "string") throw invalid();
      const attempt = text(rawAttempt, 80);
      if (oauth || !/^[A-Za-z0-9-]+$/.test(attempt)) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256),
          pluginId = extId(rawId),
          serverId = extId(rawServer);
        const ticket: NonNullable<typeof oauth> = {
          id: attempt,
          owner,
          project,
          serverId,
          cancelled: false,
        };
        oauth = ticket;
        try {
          const repo = await host.checkRepo(project);
          const service = await ownedService(
            owner,
            repo,
            version,
            pluginId,
            serverId,
          );
          if (service.authorization === "authorized") throw invalid();
          if (ticket.cancelled) throw Error("oauth_cancelled");
          const prepared = host.snapshot(
            await host.query({
              op: "pluginsExternalAuth",
              repo,
              version,
              pluginId,
              serverId,
              action: "oauth_prepare",
            }),
          );
          ownerIs(owner);
          if (ticket.cancelled) throw Error("oauth_cancelled");
          ticket.version = prepared.version;
          await host.oauth(project, prepared.version, serverId, pluginId);
          ownerIs(owner);
          if (ticket.cancelled) throw Error("oauth_cancelled");
          return host.snapshot(
            await host.query({ op: "pluginsSettings", repo }),
          );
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
        await host.cancelOAuth(ticket.project, ticket.version, ticket.serverId);
    },
    pluginsExternalProbe(
      project: unknown,
      revision: unknown,
      rawId: unknown,
      rawServer: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length || typeof project !== "string") throw invalid();
      return run(async (owner): Promise<ExternalProbe> => {
        const version = text(revision, 256);
        const repo = await host.checkRepo(project);
        ownerIs(owner);
        const raw = await host.query({
          op: "pluginsExternalProbe",
          repo,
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
            tools: unique(
              list(row.tools, 128, (value) => {
                const tool = extObject(value);
                return {
                  name: toolName(tool.name),
                  ...(tool.description
                    ? { description: copy(tool.description, 512) }
                    : {}),
                };
              }),
              (tool) => tool.name,
            ),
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
      if (extra.length || typeof project !== "string") throw invalid();
      const enabledTools = unique(list(rawTools, 32, toolName), (tool) => tool);
      return run(async (owner) => {
        const version = text(revision, 256);
        const repo = await host.checkRepo(project);
        const pluginId = extId(rawId);
        const serverId = extId(rawServer);
        ownerIs(owner);
        if (
          !(await host.confirm(
            owner,
            "tools",
            enabledTools.length
              ? serverId + ": " + enabledTools.join(", ")
              : serverId,
          ))
        )
          throw Error("confirmation_cancelled");
        ownerIs(owner);
        const result = host.snapshot(
          await host.query({
            op: "pluginsExternalSetTools",
            repo,
            version,
            pluginId,
            serverId,
            enabledTools,
          }),
        );
        ownerIs(owner);
        return result;
      });
    },
    pluginsPortableExport(
      project: unknown,
      revision: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const version = text(revision, 256);
        const raw = await host.query({
          op: "pluginsPortableExport",
          repo: host.resolveRepo(project),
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
      project: unknown,
      revision: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner): Promise<PluginImportPreview | null> => {
        current = undefined;
        const repo = host.resolveRepo(project);
        const version = text(revision, 256);
        const content = await host.readPortable(owner);
        if (content === null) return null;
        if (Buffer.byteLength(content) > MAX_PORTABLE_BYTES)
          throw Error("plugin_import_too_large");
        ownerIs(owner);
        const raw = await host.query({
          op: "pluginsPortablePreview",
          repo,
          version,
          content,
        });
        const changes = parsed(() =>
          unique(
            list(versioned(raw, version).changes, MAX_ENTRIES, (item) => {
              const row = extObject(item);
              return {
                id: extId(row.id),
                kind: enumValue(row.kind, [
                  "add",
                  "update",
                  "skip",
                  "conflict",
                ]),
                ...(row.reason ? { reason: text(row.reason, 128) } : {}),
                ...(row.desired
                  ? { desired: portableFacts(row.desired, extId(row.id)) }
                  : {}),
                ...(row.previous
                  ? { previous: portableFacts(row.previous, extId(row.id)) }
                  : {}),
                details: unique(
                  list(row.details, 64, portableDetail),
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
          ticket: retain(owner, repo, version, {
            kind: "import",
            content,
            applicable,
          }),
          changes,
        };
      });
    },
    pluginsPortableImport(
      project: unknown,
      ticket: unknown,
      ...extra: unknown[]
    ) {
      if (extra.length) throw invalid();
      return run(async (owner) => {
        const staged = exact(owner, host.resolveRepo(project), ticket);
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
            repo: staged.repo,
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
