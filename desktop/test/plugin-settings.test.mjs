import assert from "node:assert/strict";
import test from "node:test";
import {
  createPluginSettingsHandlers,
  visiblePluginSnapshot,
} from "../src/main/plugin-settings.ts";

const item = {
  id: "context7",
  name: "Context7",
  description: "Official documentation",
  version: "1.0.0",
  icon: "context7",
  authKind: "optionalKey",
  options: [],
  installed: true,
  enabled: true,
  hasCredential: false,
  status: "enabled",
  mcpStatus: "not_checked",
  skillStatus: "mounted",
  mcp: {
    id: "context7",
    transport: "streamable_http",
    endpoint: "https://mcp.context7.com/mcp",
    enabledTools: ["lookup"],
  },
  skill: { name: "context7", description: "Look up documentation" },
};
const revision = "fixture-revision";
const snapshot = { version: revision, items: [item] };
const registered = ["/registered/a", "/registered/b"];
function setup() {
  const calls = [];
  const currentOwner = {};
  let mounted;
  const f = {
    response: snapshot,
    routes: createPluginSettingsHandlers({
      owner: () => currentOwner,
      cliExcludedRepos: () => registered.slice(),
      startOAuth: (revision, server, pluginId, _google, githubAttemptId) => {
        calls.push({
          op: "oauthStart",
          revision,
          server,
          pluginId,
          ...(githubAttemptId ? { githubAttemptId } : {}),
        });
        return f.oauth;
      },
      cancelOAuth: async (project, revision, server) => {
        calls.push({ op: "oauthCancel", project, revision, server });
      },
      query: async (req) => {
        calls.push({ ...req });
        return req.op === "pluginsGhStatus"
          ? { status: "notAuthenticated", privateOutput: "must-not-leak" }
          : f.response;
      },
      protectedInput: () => ({
        mount: async (scope, id, bounds) => {
          mounted = scope;
          calls.push({ op: "mount", scope, id, bounds });
          return { ready: true, hasValue: false };
        },
        consume: async (scope) => {
          assert.equal(scope, mounted);
          return "synthetic-secret";
        },
        complete: (scope, saved) =>
          calls.push({ op: "complete", scope, saved }),
      }),
    }),
  };
  return {
    ...f,
    update: (r) => (f.response = r),
    setOAuth: (result) => (f.oauth = result),
    calls,
  };
}

const guide = {
  ...item,
  id: "google-workspace",
  name: "Google Workspace",
  authKind: "googleWorkspace",
  hasCredential: false,
  mcp: {
    id: "clew_google_workspace",
    transport: "google",
    enabledTools: ["search_drive"],
  },
  google: {
    callback: "http://127.0.0.1:42863/api/handoff/google/callback",
    hasClient: false,
    gmail: false,
    drive: false,
    writeState: { gmail: "needsAuthorization", drive: "needsAuthorization" },
  },
};
test("native Google settings expose only the exact callback and public connection state", async () => {
  const view = (google) =>
    visiblePluginSnapshot({ version: revision, items: [{ ...guide, google }] })
      .items[0];
  assert.deepEqual(
    view({ ...guide.google, clientSecret: "secret", refreshToken: "hidden" }),
    guide,
  );
  for (const v of [
    undefined,
    { ...guide.google, callback: "https://example.invalid" },
    { ...guide.google, writeState: { drive: "unknown" } },
  ])
    assert.throws(() => view(v));
  const f = setup();
  f.update({
    version: revision,
    items: [{ ...guide, authorization: "unavailable" }],
  });
  await assert.rejects(
    f.routes.pluginsOAuthStart(undefined, revision, guide.id, "attempt"),
    /invalid_plugin_request/,
  );
  f.update({ version: revision, items: [guide] });
  await assert.rejects(f.routes.pluginsCheck(undefined, revision, guide.id));
  await f.routes.pluginsOAuthStart(undefined, revision, guide.id, "attempt", {
    clientId: "fixture",
    clientSecret: "private",
  });
  assert.ok(
    f.calls.some(
      (c) => c.op === "oauthStart" && c.server === "clew_google_workspace",
    ),
  );
  assert.ok(!JSON.stringify(f.calls).includes("private"));
});
test("Google Web client JSON uses only the two fields, requires the exact callback and ignores supplied token endpoints", async () => {
  const { parseGoogleClient, setupLinks } =
    await import("../src/renderer/google-setup.ts");
  const web = {
    client_id: "fixture",
    client_secret: "secret",
    redirect_uris: [guide.google.callback],
    project_id: "project-1",
    token_uri: "https://other.invalid",
  };
  const json = JSON.stringify({ web });
  assert.deepEqual(parseGoogleClient(json, guide.google.callback), {
    client: { clientId: "fixture", clientSecret: "secret" },
    project: "project-1",
  });
  assert.ok(parseGoogleClient(json, "other").error);
  assert.deepEqual(
    parseGoogleClient(
      JSON.stringify({ installed: web }),
      "http://127.0.0.1:12345/callback",
    ).client,
    { clientId: "fixture", clientSecret: "secret", desktop: true },
  );
  assert.match(
    setupLinks(true, false, web.project_id).apis,
    /gmail.googleapis.com&project=project-1$/,
  );
});
test("only known safe fields go back to ordinary renderer", () => {
  const data = visiblePluginSnapshot({
    ...snapshot,
    items: [
      {
        ...item,
        secret: "synthetic-private",
        diagnostic: "upstream echoed synthetic-private",
        mcp: { ...item.mcp, authorization: "synthetic-private" },
      },
    ],
  });
  assert.deepEqual(data, snapshot);
  assert.throws(
    () =>
      visiblePluginSnapshot({
        ...snapshot,
        items: [
          {
            ...item,
            mcp: { ...item.mcp, endpoint: "https://secret@example.com/mcp" },
          },
        ],
      }),
    /invalid_data_reply/,
  );
});

test("remote settings read, edit and check are global even with a historical project selected", async () => {
  const { routes, calls } = setup();
  await routes.pluginsSettings();
  await routes.pluginsWrite("project", revision, "context7", "install");
  await routes.pluginsCheck("history-only", revision, "context7");
  assert.deepEqual(calls, [
    { op: "pluginsSettings" },
    {
      op: "pluginsWrite",
      version: revision,
      pluginId: "context7",
      action: "install",
    },
    {
      op: "pluginsCheck",
      version: revision,
      pluginId: "context7",
    },
  ]);
  await assert.rejects(
    routes.pluginsWrite(
      "project",
      revision,
      "context7",
      "install",
      "raw-secret",
    ),
    /invalid_plugin_request/,
  );
  await routes.pluginsCheck(undefined, revision, "context7");
  assert.equal("repo" in calls.at(-1), false);
  await assert.rejects(
    routes.pluginsCheck(undefined, revision, "context7", "raw-repo"),
    /invalid_plugin_request/,
  );
});

test("credential destination uses plugin and revision; stale writer does not consume or save", async () => {
  const { routes, update, calls } = setup();
  const bounds = { x: 10, y: 10, width: 300, height: 30 };
  await routes.pluginProtectedKeyMount(
    "project",
    revision,
    "context7",
    "native-field",
    bounds,
  );
  update({ ...snapshot, version: "later-revision" });
  await assert.rejects(
    routes.pluginsWrite("project", revision, "context7", "credential_save"),
    /version_conflict/,
  );
  assert(!calls.some((call) => call.op === "pluginsWrite"));
  update(snapshot);
  const result = await routes.pluginsWrite(
    "project",
    revision,
    "context7",
    "credential_save",
  );
  assert.deepEqual(result, snapshot);
  assert.equal(
    calls.find((call) => call.op === "pluginsWrite").secret,
    "synthetic-secret",
  );
  assert.equal(calls.at(-1).saved, true);
});

test("per-plugin controls: choices are validated against the scoped catalog, and gh output never reaches renderer", async () => {
  const { routes, update, calls } = setup();
  update({
    ...snapshot,
    items: [
      {
        ...item,
        id: "github",
        icon: "github",
        authKind: "githubDevice",
        localCli: true,
        options: [
          { id: "readonly", label: "Read only", kind: "toggle", value: true },
          {
            id: "toolsets",
            label: "Toolsets",
            kind: "multiSelect",
            value: ["repos"],
            choices: [
              { id: "repos", label: "Repos" },
              { id: "issues", label: "Issues" },
            ],
          },
        ],
      },
    ],
  });
  await assert.rejects(
    routes.pluginsWrite("project", revision, "github", "set_options", {
      toolsets: ["*"],
    }),
    /invalid_plugin_request/,
  );
  await assert.rejects(
    routes.pluginsWrite("project", revision, "github", "set_options", {
      token: "never",
    }),
    /invalid_plugin_request/,
  );
  assert(!calls.some((entry) => entry.op === "pluginsWrite"));
  await routes.pluginsWrite("project", revision, "github", "set_options", {
    readonly: false,
    toolsets: ["repos", "issues"],
  });
  assert.deepEqual(calls.find((entry) => entry.op === "pluginsWrite").options, {
    readonly: false,
    toolsets: ["repos", "issues"],
  });
  for (const project of [undefined, "project", "history-only"]) {
    assert.deepEqual(
      await routes.pluginsGhStatus(project, revision, "github"),
      {
        status: "notAuthenticated",
      },
    );
    assert.deepEqual(calls.at(-1).excludedRepos, registered);
    assert.equal("repo" in calls.at(-1), false);
  }
});

test("GitHub supports disconnect but never mounts or saves a manual key", async () => {
  const { routes, update } = setup();
  update({
    ...snapshot,
    items: [
      {
        ...item,
        id: "github",
        authKind: "githubDevice",
        githubDeviceConnected: true,
      },
    ],
  });
  await assert.rejects(
    routes.pluginProtectedKeyMount(undefined, revision, "github", "field", {}),
    /invalid_plugin_request/,
  );
  await assert.rejects(
    routes.pluginsWrite(undefined, revision, "github", "credential_save"),
    /invalid_plugin_request/,
  );
  await routes.pluginsWrite(undefined, revision, "github", "credential_clear");
});

test("GitHub device sign-in requires the configured built-in and returns only public state", async () => {
  const { routes, update, setOAuth, calls } = setup();
  const github = {
    ...item,
    id: "github",
    authKind: "githubDevice",
    hasCredential: true,
    mcp: {
      ...item.mcp,
      id: "clew_github",
      endpoint: "https://api.githubcopilot.com/mcp/",
    },
  };
  const start = () =>
    routes.pluginsOAuthStart(undefined, revision, "github", "attempt");
  for (const change of [
    {},
    { githubDeviceLogin: true, enabled: false },
    { githubDeviceLogin: true, authorization: "unavailable" },
    { githubDeviceLogin: true, mcp: item.mcp },
    { githubDeviceLogin: true, githubDeviceConnected: true },
  ]) {
    update({ ...snapshot, items: [{ ...github, ...change }] });
    await assert.rejects(start(), /invalid_plugin_request/);
  }
  assert.equal(
    calls.some((c) => c.op === "oauthStart"),
    false,
  );
  update({ ...snapshot, items: [{ ...github, githubDeviceLogin: true }] });
  let finish;
  setOAuth(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  const login = start();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(calls.at(-1).server, "clew_github");
  assert.equal(calls.at(-1).githubAttemptId, "attempt");
  update({
    ...snapshot,
    items: [
      {
        ...github,
        githubDeviceLogin: true,
        githubDeviceConnected: true,
        userCode: "AAAA-BBBB",
        accessToken: "private",
      },
    ],
  });
  finish();
  const reply = await login;
  assert.equal(reply.items[0].githubDeviceConnected, true);
  assert.doesNotMatch(JSON.stringify(reply), /AAAA-BBBB|private/);
});

test("Notion authorization never accepts a caller-chosen MCP server and cancels only the owned attempt", async () => {
  const { routes, update, setOAuth, calls } = setup();
  update({
    ...snapshot,
    items: [
      {
        ...item,
        id: "notion",
        icon: "notion",
        authKind: "oauth",
        authorization: "signedOut",
        mcp: {
          ...item.mcp,
          id: "clew_notion",
          endpoint: "https://mcp.notion.com/mcp",
        },
      },
    ],
  });
  let finish;
  setOAuth(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  const running = routes.pluginsOAuthStart(
    undefined,
    revision,
    "notion",
    "attempt",
  );
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(
    calls.find((entry) => entry.op === "oauthStart").server,
    "clew_notion",
  );
  await routes.pluginsOAuthCancel("another-attempt");
  assert.equal(calls.filter((entry) => entry.op === "oauthCancel").length, 0);
  await routes.pluginsOAuthCancel("attempt");
  assert.equal(calls.filter((entry) => entry.op === "oauthCancel").length, 1);
  finish();
  await assert.rejects(running, /oauth_cancelled/);
  await assert.rejects(
    routes.pluginProtectedKeyMount("project", revision, "notion", "field", {}),
    /invalid_plugin_request/,
  );
});

test("M2 status and localized option catalog survive projection without inventing auth", () => {
  const result = visiblePluginSnapshot({
    version: revision,
    items: [
      {
        ...item,
        id: "github",
        icon: "github",
        authKind: "githubDevice",
        status: "needs_setup",
        mcpStatus: "needs_setup",
        localCli: true,
        options: [
          {
            id: "readonly",
            kind: "toggle",
            label: "Read-only",
            labelZh: "仅允许读取",
            descriptionZh: "定向说明",
            value: true,
          },
        ],
      },
      {
        ...item,
        id: "notion",
        icon: "notion",
        authKind: "oauth",
        status: "auth_expired",
        mcpStatus: "auth_expired",
        authorization: "expired",
        skill: null,
      },
      {
        ...item,
        id: "unavailable",
        icon: "notion",
        authKind: "oauth",
        status: "error",
        mcpStatus: "error",
        authorization: "unavailable",
      },
    ],
  });
  assert.equal(result.items[0].mcpStatus, "needs_setup");
  assert.equal(result.items[0].options[0].labelZh, "仅允许读取");
  assert.equal(result.items[1].authorization, "expired");
  assert.equal(result.items[1].skill, undefined);
  assert.equal(result.items[2].authorization, "unavailable");
});

test("a plugin with no authoritative OAuth binding does not hand off a colliding manual service", async () => {
  const { routes, update, calls } = setup();
  update({
    ...snapshot,
    items: [
      {
        ...item,
        id: "notion",
        authKind: "oauth",
        status: "error",
        diagnostic: "plugin_mcp_owner_conflict",
        mcp: { ...item.mcp, id: "clew_notion" },
      },
    ],
  });
  await assert.rejects(
    routes.pluginsOAuthStart("project", revision, "notion", "attempt"),
    /invalid_plugin_request/,
  );
  assert(!calls.some((entry) => entry.op === "oauthStart"));
});

test("schema skip diagnostics retain only bounded tool name, category and JSON pointer", () => {
  const tools = [
    {
      name: "list_issues",
      diagnostic: {
        code: "schema_external_reference",
        path: "/properties/q/$ref",
        raw: "secret",
      },
    },
  ];
  const result = visiblePluginSnapshot({
    ...snapshot,
    items: [{ ...item, diagnostic: "McpPartialTools", toolDiagnostics: tools }],
  });
  assert.deepEqual(result.items[0].toolDiagnostics, [
    {
      name: "list_issues",
      diagnostic: {
        code: "schema_external_reference",
        path: "/properties/q/$ref",
      },
    },
  ]);
  assert.throws(() =>
    visiblePluginSnapshot({
      ...snapshot,
      items: [
        {
          ...item,
          toolDiagnostics: [
            { name: "a", diagnostic: { code: "bad", path: "\nsecret" } },
          ],
        },
      ],
    }),
  );
});

test("restore uses the retained digest from the installed package and only sends the versioned action", async () => {
  const external = {
    ...item,
    id: "fixture",
    source: "external",
    authKind: "none",
    mcp: undefined,
    skill: undefined,
    origin: { kind: "local" },
    digest: "a".repeat(64),
    recoveryDigest: "b".repeat(64),
    services: [],
    skills: [],
  };
  const read = (row) =>
    visiblePluginSnapshot({ ...snapshot, items: [row] }).items[0].external;
  assert.equal(read(external).recoveryDigest, external.recoveryDigest);
  assert.equal(
    read({ ...external, recoveryDigest: null }).recoveryDigest,
    undefined,
  );
  assert.throws(() => read({ ...external, recoveryDigest: "untrusted" }));
  const { routes, calls, update } = setup();
  update({
    ...snapshot,
    items: [
      { ...external, digest: external.recoveryDigest, recoveryDigest: null },
    ],
  });
  const result = await routes.pluginsWrite(
    undefined,
    revision,
    external.id,
    "restore",
  );
  assert.deepEqual(calls, [
    {
      op: "pluginsWrite",
      version: revision,
      pluginId: external.id,
      action: "restore",
    },
  ]);
  assert.equal(result.items[0].external.digest, external.recoveryDigest);
  await assert.rejects(
    routes.pluginsWrite(undefined, revision, external.id, "restore", {
      digest: "other",
    }),
  );
});

test("cleanup retry sends its own action and preserves the installed plugin", async () => {
  const { routes, calls } = setup();
  const result = await routes.pluginsWrite(
    undefined,
    revision,
    item.id,
    "retry_cleanup",
  );
  assert.deepEqual(calls, [
    {
      op: "pluginsWrite",
      version: revision,
      pluginId: item.id,
      action: "retry_cleanup",
    },
  ]);
  assert.equal(result.items[0].installed, true);
});
