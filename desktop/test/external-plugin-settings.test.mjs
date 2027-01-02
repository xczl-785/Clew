import assert from "node:assert/strict";
import { test } from "node:test";
import {
  createExternalPluginHandlers,
  visibleExternalPackage,
  MAX_PORTABLE_BYTES,
} from "../src/main/external-plugin-settings.ts";
import { visiblePluginSnapshot } from "../src/main/plugin-settings.ts";

const sha = "a".repeat(40),
  digest = "b".repeat(64);
const data = {
  id: "weather-notes",
  title: "Weather notes",
  version: "1.0.0",
  description: "Read documentation.",
  digest,
  source: {
    kind: "github",
    repository: "https://github.com/example/repo",
    commit: sha,
  },
  services: [
    {
      id: "weather",
      auth: "discover_at_connection",
      transport: "streamable_http",
      endpoint: "https://docs.invalid/mcp",
      headers: { Authorization: "NATIVE_SECRET_NEVER_VISIBLE" },
    },
    {
      id: "script",
      auth: "not_applicable",
      transport: "stdio",
      command: "/private/test",
      blockedReason: "unsupported_transport",
    },
  ],
  skills: [{ name: "weather-notes", description: "Reference notes." }],
};
const externalState = {
  version: "rev1",
  items: [
    {
      ...data,
      source: "external",
      origin: data.source,
      authKind: "none",
      installed: true,
      enabled: true,
      hasCredential: false,
      status: "enabled",
      mcpStatus: "not_checked",
      skillStatus: "mounted",
    },
  ],
};
function fixture(overrides = {}, now) {
  const calls = [],
    prompts = [],
    writes = [];
  let owner = 1;
  let allow = true;
  const scope = [];
  const host = {
    owner: () => owner,
    query: async (request) => {
      calls.push({ ...request });
      switch (request.op) {
        case "pluginsExternalPreview":
          return {
            version: request.version,
            package:
              request.source.kind === "local"
                ? {
                    ...data,
                    source: { kind: "local", path: "/native/selection" },
                  }
                : data,
          };
        case "pluginsExternalRegistry":
          return {
            entries: [
              {
                id: "fixture",
                name: "Test repo",
                repository: data.source.repository,
                reference: "fixed-ref",
              },
            ],
          };
        case "pluginsPortableExport":
          return {
            version: request.version,
            content: '{"schema":1,"plugins":[]}',
          };
        case "pluginsPortablePreview":
          return {
            version: request.version,
            changes: [
              {
                id: "weather-notes",
                kind: "add",
                details: [],
                prerequisites: [],
              },
            ],
          };
        case "pluginsExternalProbe":
          return {
            version: request.version,
            status: "available",
            tools: [
              {
                name: "read_weather",
                schemaSupported: true,
                description: "Read weather.",
              },
            ],
          };
        default:
          return externalState;
      }
    },
    snapshot: visiblePluginSnapshot,
    selectDirectory: async () => "/native/selection",
    readPortable: async () => '{"schema":1,"plugins":[]}',
    savePortable: async (_owner, value) => {
      writes.push(value);
      return true;
    },
    confirm: async (...args) => {
      prompts.push(args);
      return allow;
    },
    protectedInput: () => ({
      mount: async (...args) => {
        assert.equal(args[3], "bearer");
        scope.push(args[0]);
        return { ready: true, hasValue: false };
      },
      consume: async (request) => {
        if (!scope.includes(request)) throw Error("stale_native_credential");
        return "fixture-only-bearer";
      },
      complete: (...args) => scope.push(args),
    }),
    oauth: async () => {},
    cancelOAuth: async () => {},
    ...overrides,
  };
  const handlers = createExternalPluginHandlers(host, now);
  return {
    handlers,
    calls,
    prompts,
    writes,
    changeOwner: () => ++owner,
    deny: () => {
      allow = false;
    },
    scope,
  };
}

test("large installations, service declarations and migration previews keep per-entry validation", async () => {
  const services = Array.from({ length: 65 }, (_, i) => ({
    ...data.services[0],
    id: "notes-" + i,
  }));
  const items = services.map(({ id }) => ({
    ...externalState.items[0],
    id,
    services: [],
  }));
  items[0].services = services;
  const visible = visiblePluginSnapshot({ ...externalState, items });
  assert.equal(visible.items.length, 65);
  assert.equal(visible.items[0].external.services.length, 65);
  const changes = items.map(({ id }) => ({
    id,
    kind: "add",
    prerequisites: [],
    details: [],
  }));
  const id = changes[0].id;
  changes[0].desired = {
    kind: "external",
    id,
    enabled: true,
    source: { kind: "local", digest },
    tools: services.map(({ id }) => ({ serverId: id, enabledTools: ["read"] })),
  };
  changes[0].details = services.map(({ id }) => ({
    field: "wanted_tools",
    serverId: id,
    before: null,
    after: ["read"],
  }));
  const { handlers } = fixture({
    query: async () => ({ version: "rev1", changes }),
  });
  const preview = await handlers.pluginsPortablePreview(undefined, "rev1");
  assert.equal(preview.changes.length, 65);
  assert.equal(preview.changes[0].desired.tools.length, 65);
  assert.equal(preview.changes[0].details.length, 65);
  services[64].id = services[0].id;
  assert.throws(() => visiblePluginSnapshot({ ...externalState, items }));
});

test("external snapshots omit shell commands and all credential text", () => {
  const visible = visiblePluginSnapshot(externalState);
  assert.equal(
    visible.items[0].external.services[1].blockedReason,
    "unsupported_transport",
  );
  assert.equal(visible.items[0].mcp, undefined);
  assert.doesNotMatch(
    JSON.stringify(visible),
    /NATIVE_SECRET|\/private\/test|Authorization/,
  );
  assert.throws(() =>
    visibleExternalPackage({
      ...data,
      services: [
        {
          ...data.services[0],
          endpoint: "https://private:secret@docs.invalid",
        },
      ],
    }),
  );
});

test("preview cannot install, confirmation pins SHA and digest, only native local paths are accepted", async () => {
  const { handlers, calls, prompts } = fixture();
  await assert.rejects(
    handlers.pluginsExternalPreview("abc", "rev1", "local", "/renderer/path"),
    /invalid_plugin_request/,
  );
  const preview = await handlers.pluginsExternalPreview(
    "history-only",
    "rev1",
    "github",
    "https://github.com/example/repo/tree/main",
  );
  assert.equal(preview.kind, "package");
  assert.deepEqual(
    calls.map((x) => x.op),
    ["pluginsExternalPreview"],
  );
  assert.equal(prompts.length, 0);
  // The native review ticket is still bound to document and payload, not to
  // a project. Changing the selected project does not change that authority.
  await handlers.pluginsExternalInstall(undefined, preview.ticket);
  assert.equal(prompts.length, 1);
  assert.deepEqual(calls[1], {
    op: "pluginsExternalInstall",
    version: "rev1",
    source: {
      kind: "github",
      repository: data.source.repository,
      reference: sha,
    },
    expectedId: data.id,
    expectedDigest: digest,
  });
  await assert.rejects(
    handlers.pluginsExternalInstall("abc", preview.ticket),
    /plugin_review_expired/,
  );
  const local = await handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "local",
  );
  assert.equal(local.package.source.path, "/native/selection");
});

test("a new window owner or denied native confirmation cannot apply a review", async () => {
  const f = fixture();
  const staged = await f.handlers.pluginsExternalPreview(
    "abc",
    "rev1",
    "local",
  );
  f.deny();
  assert.equal(
    await f.handlers.pluginsExternalInstall("abc", staged.ticket),
    null,
  );
  f.changeOwner();
  await assert.rejects(
    f.handlers.pluginsExternalInstall("abc", staged.ticket),
    /plugin_review_expired/,
  );
  assert.equal(f.calls.length, 1);
});

test("registry entries only select the original repository and explicit ref", async () => {
  const { handlers, calls } = fixture();
  await assert.rejects(
    handlers.pluginsExternalPreview(
      "abc",
      "rev1",
      "registry",
      "https://unverified.invalid/index.json",
    ),
  );
  const preview = await handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "registry",
    "https://raw.githubusercontent.com/example/a/main/index.json",
  );
  assert.deepEqual(preview.entries, [{ id: "fixture", name: "Test repo" }]);
  await assert.rejects(
    handlers.pluginsExternalChoose("abc", preview.ticket, "elsewhere"),
  );
  await handlers.pluginsExternalChoose("abc", preview.ticket, "fixture");
  assert.deepEqual(calls[1].source, {
    kind: "github",
    repository: data.source.repository,
    reference: "fixed-ref",
  });
});

test("portable files stay native and application can only use the exact previewed content", async () => {
  const { handlers, calls, writes } = fixture();
  const preview = await handlers.pluginsPortablePreview(undefined, "rev1");
  assert.equal("content" in preview, false);
  assert.deepEqual(preview.changes, [
    { id: "weather-notes", kind: "add", details: [], prerequisites: [] },
  ]);
  await assert.rejects(async () =>
    handlers.pluginsPortableImport(undefined, preview.ticket, "{}"),
  );
  await handlers.pluginsPortableImport(undefined, preview.ticket);
  assert.equal(calls[0].content, calls[1].content);
  assert.equal(await handlers.pluginsPortableExport(undefined, "rev1"), true);
  assert.deepEqual(writes, [calls[1].content]);
  const rejected = fixture({
    readPortable: async () => "x".repeat(MAX_PORTABLE_BYTES + 1),
  });
  await assert.rejects(
    rejected.handlers.pluginsPortablePreview(undefined, "rev1"),
    /plugin_import_too_large/,
  );
  assert.equal(rejected.calls.length, 0);
});

test("canonical before/after details and local prerequisites cross IPC without arbitrary sidecar data", async () => {
  const detail = { field: "drive_write", before: false, after: true };
  const tools = {
    field: "local_tools",
    serverId: "weather_mcp",
    before: ["weather_read"],
    after: [],
  };
  const row = {
    id: "weather-notes",
    kind: "update",
    details: [detail, tools],
    prerequisites: ["drive_write_scope_required", "local_tool_confirmation"],
  };
  const get = (changes) =>
    fixture({
      query: async ({ version }) => ({ version, changes }),
    }).handlers.pluginsPortablePreview(undefined, "rev1");
  const before = await get([
    {
      ...row,
      token: "must not cross IPC",
      details: [{ ...detail, token: "private" }, tools],
    },
  ]);
  assert.deepEqual(before.changes, [row]);
  for (const bad of [
    { ...row, details: undefined },
    { ...row, details: [{ ...detail, after: ["false"] }] },
    { ...row, details: [{ ...tools, after: ["*"] }] },
    { ...row, details: [{ ...tools, serverId: undefined }] },
    { ...row, details: [{ ...detail, serverId: "weather_mcp" }] },
    { ...row, details: [{ ...detail, field: "unknown" }] },
    { ...row, details: [detail, detail] },
    { ...row, prerequisites: ["raw-oauth-token"] },
  ])
    await assert.rejects(() => get([bad]), /invalid_data_reply/);
});

test("probe is independent of enabled tool selection; wildcards and duplicates are rejected", async () => {
  const { handlers, calls, prompts } = fixture();
  const probe = await handlers.pluginsExternalProbe(
    "abc",
    "rev1",
    data.id,
    "weather",
  );
  assert.deepEqual(probe.tools, [
    {
      name: "read_weather",
      schemaSupported: true,
      description: "Read weather.",
    },
  ]);
  assert.equal(prompts.length, 0);
  for (const draft of [["*"], ["read_weather", "read_weather"]]) {
    await assert.rejects(async () =>
      handlers.pluginsExternalSetTools(
        "abc",
        "rev1",
        data.id,
        "weather",
        draft,
      ),
    );
  }
  await handlers.pluginsExternalSetTools("abc", "rev1", data.id, "weather", [
    "read_weather",
  ]);
  assert.equal(prompts.length, 1);
  assert.deepEqual(calls.at(-1).enabledTools, ["read_weather"]);
});

test("external probes keep the full MCP directory, descriptions and rejected schema diagnostics", async () => {
  const tools = Array.from({ length: 256 }, (_, i) => ({
    name: `_tool.${i}`,
    schemaSupported: true,
  }));
  tools[0].description = "x".repeat(2046) + "\n!";
  tools[128] = {
    name: ".incompatible",
    schemaSupported: false,
    schemaDiagnostic: { code: "schema_invalid", path: "/properties/query" },
  };
  const { handlers } = fixture({
    query: async () => ({ version: "rev1", status: "available", tools }),
  });
  const probe = () =>
    handlers.pluginsExternalProbe(undefined, "rev1", data.id, "weather");
  const result = await probe();
  assert.equal(result.tools.length, 256);
  assert.equal(result.tools[0].description, "x".repeat(2046) + " !");
  assert.deepEqual(result.tools[128], tools[128]);
  tools.push({ name: "extra", schemaSupported: true });
  await assert.rejects(probe(), /invalid_data_reply/);
});

test("Bearer data never comes from the renderer and is bound to a single installed plugin service", async () => {
  const { handlers, calls, scope } = fixture();
  await assert.rejects(async () =>
    handlers.pluginsExternalAuth(
      "abc",
      "rev1",
      data.id,
      "weather",
      "bearer_save",
      "raw renderer text",
    ),
  );
  await assert.rejects(
    handlers.pluginsExternalKeyMount(
      "abc",
      "rev1",
      data.id,
      "script",
      "field",
      {},
    ),
  );
  await handlers.pluginsExternalKeyMount(
    "abc",
    "rev1",
    data.id,
    "weather",
    "field",
    {},
  );
  await handlers.pluginsExternalAuth(
    "abc",
    "rev1",
    data.id,
    "weather",
    "bearer_save",
  );
  const submitted = calls.find((it) => it.op === "pluginsExternalAuth");
  assert.equal(submitted.secret, "fixture-only-bearer");
  assert.deepEqual(JSON.parse(scope[0]), [
    "external_plugin_credential",
    "rev1",
    data.id,
    "weather",
  ]);
  assert.deepEqual(scope.at(-1), [scope[0], true]);
});

test("local probes and grants require native launch review in the registered project", async () => {
  const launch = {
    command: "/opt/sample",
    args: ["--demo"],
    cwd: "sub",
    envVars: ["DEMO"],
  };
  const state = structuredClone(externalState);
  state.items[0].services = [
    { id: "script", auth: "not_applicable", transport: "stdio", launch },
  ];
  assert.equal(
    JSON.stringify(visiblePluginSnapshot(state)).includes("/opt/sample"),
    false,
  );
  let repo = "/repo";
  const sent = [];
  const { handlers, prompts } = fixture({
    checkRepo: async (id) => {
      assert.equal(id, "abc");
      return repo;
    },
    query: async (req) => {
      if (req.op === "pluginsSettings") return state;
      sent.push(req);
      return req.op === "pluginsExternalProbe"
        ? { version: "rev1", status: "available", tools: [] }
        : state;
    },
  });
  const args = ["abc", "rev1", data.id, "script"];
  await handlers.pluginsExternalProbe(...args);
  await handlers.pluginsExternalSetTools(...args, ["read"]);
  await assert.rejects(
    handlers.pluginsExternalSetTools(undefined, "rev1", data.id, "script", {
      deniedTools: [],
    }),
    /mcp_project_required/,
  );
  await handlers.pluginsExternalSetTools(...args, { deniedTools: [] });
  assert.deepEqual(
    sent.map((row) => row.repo),
    [repo, repo, repo],
  );
  assert.deepEqual(
    prompts.map((row) => row[1]),
    ["stdio", "stdio", "stdio"],
  );
  assert.match(prompts[0][2], /sample.*--demo.*sub.*DEMO/s);
  assert.match(prompts[1][2], /read/);
  assert.match(prompts[2][2], /默认准入发现并验证通过的工具/);
  assert.deepEqual(sent[2].deniedTools, []);
  for (const accept of [false, true]) {
    repo = "/repo";
    const other = fixture({
      checkRepo: async () => repo,
      query: async (req) => {
        assert.equal(req.op, "pluginsSettings");
        return state;
      },
      confirm: async () => {
        repo = "/changed";
        return accept;
      },
    });
    await assert.rejects(
      other.handlers.pluginsExternalProbe(...args),
      accept ? /mcp_project_required/ : /confirmation_cancelled/,
    );
  }
});

test("default tool policy preserves an explicit empty deny set and accepts over 32 excluded names", async () => {
  const { handlers, calls, prompts } = fixture();
  for (const deniedTools of [
    [],
    Array.from({ length: 40 }, (_, i) => "excluded_" + i),
  ]) {
    await handlers.pluginsExternalSetTools("abc", "rev1", data.id, "weather", {
      deniedTools,
    });
    assert.deepEqual(calls.at(-1).deniedTools, deniedTools);
    assert.equal(Object.hasOwn(calls.at(-1), "enabledTools"), false);
  }
  assert.equal(prompts.length, 2);
  for (const invalid of [
    { deniedTools: ["*"] },
    { deniedTools: ["x", "x"] },
    { deniedTools: [], enabledTools: [] },
  ]) {
    await assert.rejects(async () =>
      handlers.pluginsExternalSetTools(
        "abc",
        "rev1",
        data.id,
        "weather",
        invalid,
      ),
    );
  }
  await handlers.pluginsExternalSetTools("abc", "rev1", data.id, "weather", []);
  assert.deepEqual(calls.at(-1).enabledTools, []);
  assert.equal(Object.hasOwn(calls.at(-1), "deniedTools"), false);
});

test("external policy snapshot distinguishes inactive, default, and intended-only grants", () => {
  const item = visibleExternalPackage({
    ...data,
    services: [
      {
        ...data.services[0],
        id: "inactive",
        deniedTools: null,
        desiredDeniedTools: null,
      },
      {
        ...data.services[0],
        id: "default",
        deniedTools: [],
        desiredDeniedTools: [],
      },
      {
        ...data.services[0],
        id: "pending",
        deniedTools: null,
        desiredDeniedTools: ["private_read"],
      },
    ],
  });
  assert.equal(Object.hasOwn(item.services[0], "deniedTools"), false);
  assert.deepEqual(item.services[1].deniedTools, []);
  assert.equal(Object.hasOwn(item.services[2], "deniedTools"), false);
  assert.deepEqual(item.services[2].desiredDeniedTools, ["private_read"]);
  assert.doesNotMatch(JSON.stringify(item), /NATIVE_SECRET_NEVER_VISIBLE/);
});

test("background update lookup is read-only, deduplicated and reuses the head for a new installed lock", async () => {
  let now = 3;
  let config = externalState;
  let finish;
  const inputs = [];
  const f = fixture(
    {
      query: async (request) => {
        inputs.push(request);
        if (request.op === "pluginsSettings") return config;
        assert.equal(request.op, "pluginsExternalUpdateStatus");
        assert.deepEqual(request.pluginIds, [data.id]);
        return new Promise((resolve) => {
          finish = () =>
            resolve({
              version: request.version,
              items: [
                { id: data.id, commit: "c".repeat(40), status: "available" },
              ],
            });
        });
      },
    },
    () => now,
  );
  const first = f.handlers.pluginsExternalUpdateStatus("rev1");
  const second = f.handlers.pluginsExternalUpdateStatus("rev1");
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(inputs.length, 2);
  assert.ok(finish);
  finish();
  assert.deepEqual(await first, await second);
  now += 11 * 60 * 60 * 1000;
  assert.equal(
    (await f.handlers.pluginsExternalUpdateStatus("rev1")).length,
    1,
  );
  assert.equal(inputs.filter((request) => request.pluginIds).length, 1);
  assert.deepEqual(await f.handlers.pluginsExternalUpdateStatus("old"), []);
  assert.equal(inputs.filter((request) => request.pluginIds).length, 1);

  config = {
    ...config,
    version: "rev2",
    items: config.items.map((item) => ({
      ...item,
      origin: { ...item.origin, commit: "c".repeat(40) },
    })),
  };
  const afterUpdate = await f.handlers.pluginsExternalUpdateStatus("rev2");
  assert.equal(afterUpdate[0].status, "current");
  assert.equal(inputs.filter((request) => request.pluginIds).length, 1);
  now += 12 * 60 * 60 * 1000;
  const afterExpiry = f.handlers.pluginsExternalUpdateStatus("rev2");
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(inputs.filter((request) => request.pluginIds).length, 2);
  finish();
  await afterExpiry;
  assert.deepEqual(f.prompts, []);
});

test("offline update checks are silent, do not steal review tickets and respect pins", async () => {
  const requests = [];
  const f = fixture({
    query: async (request) => {
      requests.push(request);
      switch (request.op) {
        case "pluginsSettings":
          return {
            version: "rev1",
            items: [
              ...externalState.items,
              {
                ...externalState.items[0],
                id: "fixed",
                origin: { ...data.source, reference: sha },
              },
            ],
          };
        case "pluginsExternalUpdateStatus":
          assert.deepEqual(request.pluginIds, [data.id]);
          throw Error("fixture_offline");
        case "pluginsExternalPreview":
          assert.equal(request.source.reference, "release/one");
          return {
            version: request.version,
            package: {
              ...data,
              source: { ...data.source, reference: "release/one" },
            },
          };
        default:
          return externalState;
      }
    },
  });
  const review = await f.handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "github",
    data.source.repository,
    "release/one",
  );
  assert.equal(review.package.source.reference, "release/one");
  assert.deepEqual(await f.handlers.pluginsExternalUpdateStatus("rev1"), []);
  assert.deepEqual(await f.handlers.pluginsExternalUpdateStatus("rev1"), []);
  assert.equal(
    requests.filter((request) => request.op === "pluginsExternalUpdateStatus")
      .length,
    1,
  );
  await f.handlers.pluginsExternalInstall(undefined, review.ticket);
  assert.equal(requests.at(-1).trackedReference, "release/one");
  assert.equal(requests.at(-1).source.reference, sha);
  assert.equal(f.prompts.length, 1);
});

test("hosted catalogs forward exact ordinary or signed HTTPS queries only to the host", async () => {
  const requests = [];
  const { handlers } = fixture({
    query: async (request) => {
      requests.push(request);
      return {
        version: "rev1",
        catalogs: [
          {
            id: "public",
            name: "Hosted catalog",
            source: { kind: "https", url: request.source.url },
            entries: [],
          },
        ],
      };
    },
  });
  for (const query of [
    "raw=1&v=2026%2B2",
    "key=stable&code=zh",
    "X-Amz-Signature=abc&sig=xyz",
    "X-Amz-Signature=abc&X-Amz-Security-Token=" + "a".repeat(2500),
  ]) {
    const url = "https://cdn.example.com/marketplace?" + query;
    const snapshot = await handlers.pluginsCatalogAdd("rev1", "https", url);
    assert.deepEqual(snapshot, {
      version: "rev1",
      catalogs: [{ id: "public", name: "Hosted catalog", entries: [] }],
    });
    assert.deepEqual(requests.at(-1), {
      op: "pluginsCatalogAdd",
      version: "rev1",
      source: { kind: "https", url },
    });
  }
  for (const rejected of [
    "http://cdn.example.com/marketplace.json?raw=1",
    "https://user:pass@example.com/catalog.json",
    "https://@cdn.example.com/marketplace.json?raw=1",
  ]) {
    await assert.rejects(handlers.pluginsCatalogAdd("rev1", "https", rejected));
  }
  await assert.rejects(
    handlers.pluginsCatalogAdd(
      "rev1",
      "github",
      "https://github.com/forge/catalog?raw=1",
    ),
  );
  assert.equal(requests.length, 4);
});

test("catalog add uses the chosen local folder; selecting a GitHub subdirectory preserves the reviewed origin and digest", async () => {
  const requests = [];
  const confirms = [];
  const catalog = {
    id: "test-market",
    name: "Test marketplace",
    entries: [
      {
        id: "weather-notes",
        name: "Weather notes",
        description: "Local forecast notes",
        source: { secret: "not a renderer field" },
      },
    ],
  };
  const pkg = {
    ...data,
    source: {
      ...data.source,
      reference: "release/pinned",
      subdirectory: "plugins/weather",
    },
  };
  const { handlers } = fixture({
    confirm: async (...args) => {
      confirms.push(args);
      return confirms.length > 1;
    },
    query: async (request) => {
      requests.push(request);
      if (
        request.op === "pluginsCatalogList" ||
        request.op === "pluginsCatalogAdd"
      )
        return { version: "rev1", catalogs: [catalog] };
      if (request.op === "pluginsCatalogSelect")
        return {
          version: "rev1",
          source: {
            kind: "github",
            repository: pkg.source.repository,
            reference: pkg.source.reference,
            subdirectory: pkg.source.subdirectory,
          },
        };
      if (request.op === "pluginsExternalPreview")
        return { version: "rev1", package: pkg };
      if (request.op === "pluginsExternalInstall") return externalState;
      throw Error("Unexpected operation: " + request.op);
    },
  });
  const list = await handlers.pluginsCatalogList();
  assert.equal(requests.length, 1);
  assert.deepEqual(requests[0], { op: "pluginsCatalogList" });
  assert(!JSON.stringify(list).includes("not a renderer field"));
  await handlers.pluginsCatalogAdd("rev1", "local");
  assert.deepEqual(requests[1].source, {
    kind: "local",
    path: "/native/selection",
  });
  const reviewed = await handlers.pluginsCatalogSelect(
    "rev1",
    "test-market",
    "weather-notes",
  );
  assert.equal(reviewed.package.source.subdirectory, "plugins/weather");
  assert.equal(requests.at(-1).source.reference, "release/pinned");
  assert.equal(confirms.length, 0);
  assert.equal(
    await handlers.pluginsExternalInstall(undefined, reviewed.ticket),
    null,
  );
  assert.equal(requests.at(-1).op, "pluginsExternalPreview");
  await handlers.pluginsExternalInstall(undefined, reviewed.ticket);
  assert.deepEqual(requests.at(-1), {
    op: "pluginsExternalInstall",
    version: "rev1",
    source: {
      kind: "github",
      repository: pkg.source.repository,
      reference: sha,
      subdirectory: "plugins/weather",
    },
    expectedDigest: digest,
    expectedId: pkg.id,
    trackedReference: "release/pinned",
  });
});

test("bundled STDIO detects missing runners or changed launch before starting any program", async () => {
  const service = {
    id: "bundled",
    transport: "stdio",
    auth: "not_applicable",
  };
  const launch = {
    command: "/opt/bin/node",
    args: ["/managed/plugin/stdout.cjs"],
    cwd: "/managed/plugin",
    envVars: [],
  };
  for (const missing of [true, false]) {
    let snapshots = 0;
    const { handlers, prompts } = fixture({
      checkRepo: async () => "/fixture/repo",
      query: async (request) => {
        // A launch must never be sent to the Rust sidecar in either case.
        assert.equal(request.op, "pluginsSettings");
        const installed = missing
          ? { ...service, launchUnavailable: "mcp_runner_unavailable" }
          : {
              ...service,
              launch:
                snapshots++ === 0
                  ? launch
                  : { ...launch, command: "/changed/node" },
            };
        return {
          ...externalState,
          items: [{ ...externalState.items[0], services: [installed] }],
        };
      },
    });
    await assert.rejects(
      handlers.pluginsExternalProbe("project", "rev1", data.id, service.id),
      missing ? /mcp_runner_unavailable/ : /plugin_launch_changed/,
    );
    assert.equal(prompts.length, missing ? 0 : 1);
    if (!missing)
      assert.match(
        prompts[0][2],
        /\/opt\/bin\/node.*\/managed\/plugin\/stdout\.cjs/s,
      );
  }
});

test("external preview exposes only declared non-secret STDIO environment constants", () => {
  const view = visibleExternalPackage({
    ...data,
    services: [
      {
        id: "script",
        auth: "not_applicable",
        transport: "stdio",
        launch: {
          command: "node",
          args: ["private-file-path"],
          envVars: ["LOCAL_TOKEN"],
          envLiterals: { LOG_LEVEL: "info", PYTHONUNBUFFERED: "1" },
        },
      },
    ],
  });
  const [service] = view.services;
  assert.deepEqual(service.envLiterals, {
    LOG_LEVEL: "info",
    PYTHONUNBUFFERED: "1",
  });
  assert.equal(service.blockedReason, undefined);
  assert.doesNotMatch(JSON.stringify(service), /LOCAL_TOKEN|private-file-path/);
});

test("native STDIO review shows package constants but not inherited values", async () => {
  const source = { ...externalState.items[0] };
  source.services = [
    {
      id: "script",
      auth: "not_applicable",
      transport: "stdio",
      launch: {
        command: "/native/node",
        args: ["/native/plugin.mjs"],
        cwd: null,
        envVars: ["LOCAL_TOKEN"],
        envLiterals: { LOG_LEVEL: "info" },
      },
    },
  ];
  let probes = 0;
  const { handlers, prompts } = fixture({
    checkRepo: async () => "/native/repo",
    query: async (request) => {
      if (request.op === "pluginsExternalProbe") {
        probes += 1;
        return { version: "rev1", status: "available", tools: [] };
      }
      return { version: "rev1", items: [source] };
    },
  });
  await handlers.pluginsExternalProbe(
    "project",
    "rev1",
    "weather-notes",
    "script",
  );
  assert.equal(probes, 1);
  assert.equal(prompts[0][1], "stdio");
  assert.match(prompts[0][2], /"LOG_LEVEL":"info"/);
  assert.match(prompts[0][2], /"LOCAL_TOKEN"/);
});

test("portable version changes remain review-only and never become an implicit install grant", async () => {
  const desired = {
    kind: "external",
    id: "weather-notes",
    enabled: true,
    source: {
      kind: "github",
      repository: data.source.repository,
      commit: sha,
      digest,
    },
    tools: [],
  };
  const { handlers, calls } = fixture({
    query: async ({ version }) => ({
      version,
      changes: [
        {
          id: "weather-notes",
          kind: "needs_review_update",
          reason: "needs_review_update",
          desired,
          details: [],
          prerequisites: [],
        },
        {
          id: "invalid-entry-2",
          kind: "conflict",
          reason: "invalid_plugin_entry",
          details: [],
          prerequisites: [],
        },
      ],
    }),
  });
  const preview = await handlers.pluginsPortablePreview(undefined, "rev1");
  assert.equal(preview.changes[0].kind, "needs_review_update");
  assert.equal(preview.changes[0].desired.source.commit, sha);
  await assert.rejects(
    handlers.pluginsPortableImport(undefined, preview.ticket),
  );
  assert.equal(calls.length, 0);
});

test("isolated plugin diagnostics expose only the entry identity and safe code", () => {
  const snapshot = visiblePluginSnapshot({
    ...externalState,
    diagnostics: [
      {
        entry: "external:broken",
        code: "invalid_plugin_configuration",
        secret: "NEVER_RENDER",
      },
    ],
  });
  assert.equal(snapshot.items[0].id, data.id);
  assert.deepEqual(snapshot.diagnostics, [
    { entry: "external:broken", code: "invalid_plugin_configuration" },
  ]);
  assert.ok(!JSON.stringify(snapshot).includes("NEVER_RENDER"));
});

test("registry skipped-row diagnostics remain visible alongside healthy choices", async () => {
  const { handlers } = fixture({
    query: async () => ({
      entries: [{ id: "healthy", repository: data.source.repository }],
      diagnostics: ["Entry 2: invalid repository or reference; skipped."],
    }),
  });
  const preview = await handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "registry",
    "https://raw.githubusercontent.com/example/repo/main/registry.json",
  );
  assert.equal(preview.entries[0].id, "healthy");
  assert.deepEqual(preview.diagnostics, [
    "Entry 2: invalid repository or reference; skipped.",
  ]);
});

test("a long package preview uses its returned current revision for the pinned installation", async () => {
  const sent = [];
  const { handlers } = fixture({
    query: async (request) => {
      sent.push(request);
      if (request.op === "pluginsExternalPreview")
        return { version: "rev-after-unrelated-edit", package: data };
      return externalState;
    },
  });
  const preview = await handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "github",
    data.source.repository,
  );
  await handlers.pluginsExternalInstall(undefined, preview.ticket);
  assert.equal(sent[1].version, "rev-after-unrelated-edit");
  assert.equal(sent[1].expectedDigest, digest);
});

test("portable update review pins downloaded commit without losing the requested tracking branch", async () => {
  const { handlers, calls } = fixture();
  const preview = await handlers.pluginsExternalPreview(
    undefined,
    "rev1",
    "github",
    data.source.repository,
    sha,
    undefined,
    "main",
  );
  await handlers.pluginsExternalInstall(undefined, preview.ticket);
  assert.equal(calls[0].source.reference, sha);
  assert.equal(calls[1].source.reference, sha);
  assert.equal(calls[1].trackedReference, "main");
});

test("over one hundred invalid catalog rows cannot hide the healthy marketplace choice", async () => {
  const diagnostics = Array.from(
    { length: 101 },
    (_, n) => `Entry ${n + 2}: invalid source; skipped.`,
  );
  const { handlers } = fixture({
    query: async () => ({
      version: "rev1",
      catalogs: [
        {
          id: "market",
          name: "Mixed catalog",
          entries: [{ id: "healthy", name: "Healthy plugin" }],
          diagnostics,
        },
      ],
    }),
  });
  const snapshot = await handlers.pluginsCatalogList();
  assert.equal(snapshot.catalogs[0].entries[0].id, "healthy");
  assert.equal(snapshot.catalogs[0].diagnostics.length, 101);
});
