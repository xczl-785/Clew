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
function fixture(overrides = {}) {
  const calls = [],
    prompts = [],
    writes = [];
  let owner = 1;
  let allow = true;
  const scope = [];
  const handlers = createExternalPluginHandlers({
    owner: () => owner,
    resolveRepo: (project) => (project === "abc" ? "/allowed" : undefined),
    checkRepo: async (project) => {
      if (project !== "abc") throw Error("mcp_project_required");
      return "/allowed";
    },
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
            tools: [{ name: "read_weather", description: "Read weather." }],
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
  });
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
    "abc",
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
  await assert.rejects(
    handlers.pluginsExternalInstall(undefined, preview.ticket),
    /plugin_review_expired/,
  );
  await handlers.pluginsExternalInstall("abc", preview.ticket);
  assert.equal(prompts.length, 1);
  assert.deepEqual(calls[1], {
    op: "pluginsExternalInstall",
    repo: "/allowed",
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
    "abc",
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
    { name: "read_weather", description: "Read weather." },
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
  assert.deepEqual(calls[1].enabledTools, ["read_weather"]);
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
    "/allowed",
    "rev1",
    data.id,
    "weather",
  ]);
  assert.deepEqual(scope.at(-1), [scope[0], true]);
});
