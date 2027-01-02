import assert from "node:assert/strict";
import test from "node:test";
import {
  checkedMcpEdit,
  checkedMcpAuthorizationUrl,
  createMcpSettingsHandlers,
  visibleMcpRuntimeStatus,
  visibleMcpProbeTools,
} from "../src/main/mcp-settings.ts";

const version = "a".repeat(64);
test("tool names follow MCP independently of server IDs", () => {
  const enabledTools = ["_helper", ".view", "-info"];
  const edit = { action: "update", id: "valid", enabledTools };
  assert.deepEqual(checkedMcpEdit(edit).enabledTools, enabledTools);
  assert.throws(() => checkedMcpEdit({ ...edit, id: "_server" }));
  const tools = enabledTools.map((name) => ({ name, schemaSupported: true }));
  assert.deepEqual(visibleMcpProbeTools(tools), tools);
  assert.throws(() =>
    visibleMcpProbeTools([{ name: "*", schemaSupported: true }]),
  );
});

test("runtime status preserves only server identities and stable partial failure codes", () => {
  const partial = {
    state: "partial",
    serverErrors: { a: "McpTimeout", b: "McpCatalogBudget" },
  };
  assert.deepEqual(
    visibleMcpRuntimeStatus({ ...partial, diagnostic: "private" }),
    partial,
  );
  for (const serverErrors of [
    {},
    { a: "private detail" },
    { "bad id": "McpTimeout" },
  ]) {
    assert.throws(() =>
      visibleMcpRuntimeStatus({ state: "partial", serverErrors }),
    );
  }
});
const newer = "b".repeat(64);
const local = {
  id: "local",
  enabled: false,
  transport: "stdio",
  enabledTools: ["lookup"],
  allowResources: false,
};
const online = {
  id: "online",
  enabled: false,
  transport: "streamable_http",
  enabledTools: ["lookup"],
  allowResources: false,
  httpOrigin: "http://127.0.0.1:8888",
};
const result = {
  status: "available",
  cleanup: "processGroupReclaimed",
  code: null,
  tools: [{ name: "lookup", schemaSupported: true }],
};

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

function fixture() {
  const calls = [];
  let epoch = 0;
  let settings = { version, servers: [local, online] };
  let consent = async () => true;
  let repo = "/synthetic/registered";
  let launch;
  let reading;
  const handler = createMcpSettingsHandlers({
    owner: () => {
      const before = epoch;
      return {
        valid: () => epoch === before,
        githubLoginProgress: (progress) => calls.push(["progress", progress]),
        confirm: async (intent, id) => {
          calls.push(["confirm", intent, id]);
          return consent();
        },
        openAuthorization: async (id, url, checked, githubCode) => {
          if (githubCode)
            calls.push(["github-device", id, url.href, githubCode]);
          calls.push(["native-browser-confirm", id, url.origin]);
          if (!(await consent())) throw Error("oauth_cancelled");
          await checked();
          calls.push(["open-browser", url.origin]);
        },
      };
    },
    checkRepo: async (id) => {
      if (id !== "registered" || !repo) throw Error("mcp_project_required");
      return repo;
    },
    query: async (body) => {
      calls.push([body.op, body]);
      if (body.op === "mcpSettings") await reading;
      if (body.op === "mcpWrite" && body.version !== settings.version)
        throw Error("version_conflict");
      return settings;
    },
    startLogin: (body, open) => {
      calls.push(["login-private-pipe", body]);
      const r = deferred(),
        c = deferred();
      launch = { r, c, open };
      return {
        result: r.promise,
        closed: c.promise,
        cancel: () => {
          calls.push(["EOF"]);
        },
      };
    },
    startProbe: (body) => {
      calls.push(["probe", body]);
      const r = deferred(),
        c = deferred();
      launch = { r, c };
      return {
        result: r.promise,
        closed: c.promise,
        cancel: () => {
          calls.push(["EOF"]);
        },
      };
    },
  });
  return {
    ...handler,
    calls,
    launch: () => launch,
    pauseRead: (value) => {
      reading = value;
    },
    refresh: () => epoch++,
    settings: (s) => {
      settings = s;
    },
    consent: (fn) => {
      consent = fn;
    },
    repo: (path) => {
      repo = path;
    },
  };
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

test("renderer MCP edit accepts only bounded saved-settings DTOs, not launch authority", () => {
  const add = {
    action: "add",
    id: "local",
    destination: {
      transport: "stdio",
      command: "/synthetic/exe",
      args: ["literal;argument", ""],
      envVars: ["CLEW_SYNTHETIC_NAME"],
    },
  };
  assert.deepEqual(JSON.parse(JSON.stringify(checkedMcpEdit(add))), add);
  for (const attempt of [
    { ...add, approved: true },
    { ...add, repo: "/synthetic/other" },
    {
      ...add,
      destination: { ...add.destination, env: { VALUE: "synthetic" } },
    },
    { ...add, destination: { ...add.destination, args: ["zero\0byte"] } },
    {
      ...add,
      destination: {
        ...add.destination,
        args: Array(5).fill("x".repeat(4096)),
      },
    },
    { action: "setEnabled", id: "../local", enabled: true },
    { action: "setEnabled", id: "local", enabled: "yes" },
    { action: "update", id: "local" },
    { action: "remove", id: "local", timeoutMs: 1 },
  ])
    assert.throws(() => checkedMcpEdit(attempt), /invalid_mcp_edit/);
});

test("Google REST is visible only as a plugin-owned MCP and cannot reach the manual transport controls", async () => {
  const f = fixture();
  const guided = {
    ...local,
    transport: "google",
    id: "clew_google_workspace",
    owner: "plugin:google-workspace",
  };
  f.settings({ version, servers: [guided] });
  assert.deepEqual(await f.routes.mcpSettings("registered"), {
    version,
    servers: [guided],
  });
  await assert.rejects(
    f.routes.mcpCheck("registered", version, guided.id),
    /mcp_plugin_managed/,
  );
  assert(!f.calls.some(([op]) => op === "probe" || op === "confirm"));
  assert.throws(
    () =>
      checkedMcpEdit({
        action: "add",
        id: "manual",
        destination: { transport: "google" },
      }),
    /invalid_mcp_edit/,
  );
  f.settings({ version, servers: [{ ...guided, owner: "manual" }] });
  await assert.rejects(
    f.routes.mcpSettings("registered"),
    /invalid_data_reply/,
  );
});

test("global and historical-scope inventory/saves are passive and project paths are never caller-controlled", async () => {
  const f = fixture();
  f.settings({
    version,
    servers: [
      { ...local, argv: "private" },
      { ...online, url: "private" },
    ],
  });
  const list = await f.routes.mcpSettings();
  assert.deepEqual(list, { version, servers: [local, online] });
  await f.routes.mcpWrite("history-only", version, {
    action: "remove",
    id: "local",
  });
  await assert.rejects(
    f.routes.mcpCheck("history-only", version, "local"),
    /mcp_project_required/,
  );
  await assert.rejects(
    f.routes.mcpCheck(undefined, version, "local"),
    /mcp_project_required/,
  );
  await assert.rejects(
    f.routes.mcpCheck("/synthetic/other", version, "local"),
    /mcp_project_required/,
  );
  assert.deepEqual(
    f.calls.map(([k]) => k),
    ["mcpSettings", "mcpWrite", "mcpSettings", "mcpSettings", "mcpSettings"],
  );
});

test("STDIO check/enable host confirmation is cancel-safe and revalidates exact saved revision", async () => {
  const f = fixture();
  f.consent(async () => false);
  const enable = { action: "setEnabled", id: "local", enabled: true };
  for (const project of [undefined, "history-only"]) {
    await assert.rejects(
      f.routes.mcpWrite(project, version, enable),
      /mcp_project_required/,
    );
  }
  await assert.rejects(
    f.routes.mcpWrite("registered", version, enable),
    /confirmation_cancelled/,
  );
  await assert.rejects(
    f.routes.mcpCheck("registered", version, "local"),
    /confirmation_cancelled/,
  );
  assert.deepEqual(
    f.calls.map(([k]) => k),
    [
      "mcpSettings",
      "mcpSettings",
      "mcpSettings",
      "confirm",
      "mcpSettings",
      "confirm",
    ],
  );
  f.consent(async () => {
    f.settings({ version: newer, servers: [local] });
    return true;
  });
  await assert.rejects(
    f.routes.mcpWrite("registered", version, enable),
    /version_conflict/,
  );
  const before = f.calls.length;
  await assert.rejects(
    f.routes.mcpCheck("registered", version, "local"),
    /version_conflict/,
  );
  assert.deepEqual(
    f.calls.slice(before).map(([k]) => k),
    ["mcpSettings"],
  );
});

test("old document or replaced registered root cannot start probe after native consent", async () => {
  const f = fixture();
  f.consent(async () => {
    f.refresh();
    return true;
  });
  await assert.rejects(
    f.routes.mcpCheck("registered", version, "local"),
    /confirmation_cancelled/,
  );
  f.consent(async () => {
    f.repo("/synthetic/different");
    return true;
  });
  const pending = f.routes.mcpCheck("registered", version, "local");
  await assert.rejects(pending, /mcp_project_required/);
  assert.ok(!f.calls.some(([k]) => k === "probe"));
});

test("HTTP uses saved policy without STDIO dialog; one in-flight result stays fenced to its real close", async () => {
  const f = fixture();
  const checking = f.routes.mcpCheck("history-only", version, "online");
  await tick();
  assert.deepEqual(
    f.calls.map(([k]) => k),
    ["mcpSettings", "probe"],
  );
  assert.equal("repo" in f.calls[1][1], false);
  assert.equal(f.calls[1][1].version, version);
  await assert.rejects(
    f.routes.mcpCheck("registered", version, "online"),
    /mcp_check_in_progress/,
  );
  const actual = { ...result, cleanup: "transportClosed" };
  f.launch().r.resolve({ ...actual, wireFrame: "private" });
  assert.deepEqual(await checking, actual);
  await assert.rejects(
    f.routes.mcpCheck("registered", version, "online"),
    /mcp_check_in_progress/,
  );
  f.launch().c.resolve();
  await tick();
});

test("a project detach does not cancel global HTTP discovery while loading its saved transport", async () => {
  const f = fixture();
  const reading = deferred();
  f.pauseRead(reading.promise);
  const checking = f.routes.mcpCheck("registered", version, "online");
  await f.cancel("registered");
  reading.resolve();
  await tick();
  const flight = f.launch();
  await f.cancel("registered");
  assert(!f.calls.some(([k]) => k === "EOF"));
  const actual = { ...result, cleanup: "transportClosed" };
  flight.r.resolve(actual);
  flight.c.resolve();
  assert.deepEqual(await checking, actual);
});

test("navigation/closure cancels only its owned probe, awaits close, and never adopts stale status", async () => {
  const f = fixture();
  const checking = f.routes.mcpCheck("registered", version, "local");
  const failed = assert.rejects(checking, /confirmation_cancelled/);
  await tick();
  await f.cancel("another-project");
  assert.equal(f.calls.filter(([k]) => k === "EOF").length, 0);
  const close = f.cancel();
  let closed = false;
  void close.then(() => {
    closed = true;
  });
  await tick();
  assert.equal(closed, false);
  assert.equal(f.calls.filter(([k]) => k === "EOF").length, 1);
  f.launch().r.resolve(result);
  await failed;
  f.launch().c.resolve();
  await close;
  assert.equal(closed, true);
});

test("a late native yes cannot open the browser after its login owner fails", async () => {
  const f = fixture();
  f.settings({ version, servers: [{ ...online, authorization: "signedOut" }] });
  const modal = deferred();
  f.consent(() => modal.promise);
  const login = f.routes.mcpLogin(undefined, version, "online");
  const failed = assert.rejects(login, /oauth_timeout/);
  await tick();
  const owner = f.launch();
  const browser = owner.open(
    "https://auth.example.test/authorize?state=fake-nonce",
  );
  const neverOpened = assert.rejects(browser, /oauth_cancelled/);
  await tick();
  assert.equal(
    f.calls.filter(([name]) => name === "native-browser-confirm").length,
    1,
  );
  owner.r.reject(Error("oauth_timeout"));
  owner.c.resolve();
  await failed;
  modal.resolve(true);
  await neverOpened;
  assert.equal(f.calls.filter(([name]) => name === "open-browser").length, 0);
});

test("resource grant is a strict setting and resource-only STDIO still needs native consent", async () => {
  assert.equal(
    checkedMcpEdit({ action: "update", id: "local", allowResources: true })
      .allowResources,
    true,
  );
  assert.throws(
    () =>
      checkedMcpEdit({ action: "update", id: "local", allowResources: "true" }),
    /invalid_mcp_edit/,
  );
  const f = fixture();
  f.settings({
    version,
    servers: [{ ...local, enabledTools: [], allowResources: true }],
  });
  const enabled = await f.routes.mcpWrite("registered", version, {
    action: "setEnabled",
    id: "local",
    enabled: true,
  });
  assert.equal(enabled.servers[0].allowResources, true);
  assert.deepEqual(
    f.calls.map(([kind]) => kind),
    ["mcpSettings", "confirm", "mcpWrite"],
  );
});

test("probe resource result is a confirmed declaration; unknown or unconfirmed must never project it", async () => {
  const f = fixture();
  const available = f.routes.mcpCheck("registered", version, "online");
  await tick();
  f.launch().r.resolve({
    status: "available",
    cleanup: "transportClosed",
    code: null,
    tools: [],
    resources: "advertised",
  });
  assert.equal((await available).resources, "advertised");
  f.launch().c.resolve();
  await tick();
  const bad = f.routes.mcpCheck("registered", version, "online");
  const failed = assert.rejects(bad, /invalid_data_reply/);
  await tick();
  f.launch().r.resolve({
    status: "unavailable",
    cleanup: "unconfirmed",
    code: "McpCleanupUnconfirmed",
    tools: [],
    resources: "notAdvertised",
  });
  f.launch().c.resolve();
  await failed;
});

test("MCP settings keeps large manual and plugin-owned lists separate", async () => {
  const f = fixture();
  const manual = Array.from({ length: 33 }, (_, i) => ({
    ...local,
    id: "manual-" + i,
  }));
  const managed = ["context7", "github", "notion"].map((id) => ({
    ...online,
    id: "clew_" + id,
    owner: "plugin:" + id,
  }));
  f.settings({ version, servers: [...manual, ...managed] });
  const result = await f.routes.mcpSettings(undefined);
  assert.equal(result.servers.filter((item) => !item.owner).length, 33);
  assert.deepEqual(
    result.servers.slice(-3).map((item) => item.owner),
    managed.map((item) => item.owner),
  );
});

test("GitHub sign-in restricts the private handoff to the fixed device page", async () => {
  const f = fixture();
  const row = {
    ...online,
    id: "clew_github",
    owner: "plugin:github",
    httpOrigin: "https://api.githubcopilot.com",
  };
  f.settings({ version, servers: [row] });
  const login = f.startPluginLogin(
    version,
    row.id,
    "github",
    undefined,
    "attempt",
  );
  await tick();
  await assert.rejects(
    f.launch().open("https://example.com/oauth?client_id=test"),
    /invalid_data_reply/,
  );
  const progress = () => f.calls.filter(([op]) => op === "progress");
  assert.deepEqual(progress(), []);
  const confirmation = deferred();
  f.consent(() => confirmation.promise);
  const handoff = f.launch().open({ githubUserCode: "ABCD-EFGH" });
  await tick();
  assert.deepEqual(progress(), [
    ["progress", { attemptId: "attempt", phase: "confirming" }],
  ]);
  confirmation.resolve(true);
  await handoff;
  assert.deepEqual(f.calls.slice(-2), [
    ["open-browser", "https://github.com"],
    ["progress", { attemptId: "attempt", phase: "browser" }],
  ]);
  assert.deepEqual(
    f.calls.find(([op]) => op === "github-device"),
    ["github-device", row.id, "https://github.com/login/device", "ABCD-EFGH"],
  );
  f.launch().r.resolve({ authorized: true });
  f.launch().c.resolve();
  await login;
});

test("OAuth handoff never switches ownership between a plugin and a same-name manual service", async () => {
  const f = fixture();
  const collision = {
    ...online,
    id: "clew_notion",
    authorization: "signedOut",
    owner: "manual",
  };
  f.settings({ version, servers: [collision] });
  await assert.rejects(
    f.startPluginLogin(version, "clew_notion", "notion"),
    /mcp_plugin_owner_mismatch/,
  );
  assert.equal(f.calls.filter(([op]) => op === "login-private-pipe").length, 0);
  const managed = { ...collision, owner: "plugin:notion" };
  f.settings({ version, servers: [managed] });
  await assert.rejects(
    f.routes.mcpLogin("registered", version, "clew_notion"),
    /mcp_plugin_owner_mismatch/,
  );
  await assert.rejects(
    f.routes.mcpLogin("registered", version, "clew_notion", "notion"),
    /invalid_mcp_edit/,
  );
  await assert.rejects(
    f.routes.mcpLogout("registered", version, "clew_notion"),
    /mcp_plugin_managed/,
  );
  const result = f.startPluginLogin(version, "clew_notion", "notion");
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(f.calls.find(([op]) => op === "login-private-pipe")[1], {
    version,
    id: "clew_notion",
    pluginId: "notion",
  });
  f.launch().r.resolve({ version, servers: [managed] });
  f.launch().c.resolve();
  await result;
});

test("default discovery round-trips an empty deny list and more than 32 exclusions", async () => {
  const f = fixture();
  f.settings({
    version,
    servers: [{ ...local, enabledTools: [], deniedTools: [] }],
  });
  const state = await f.routes.mcpSettings("registered");
  assert.deepEqual(state.servers[0].deniedTools, []);
  await f.routes.mcpWrite("registered", version, {
    action: "setEnabled",
    id: "local",
    enabled: true,
  });
  assert.deepEqual(
    f.calls.map(([kind]) => kind),
    ["mcpSettings", "mcpSettings", "confirm", "mcpWrite"],
  );
  const deniedTools = Array.from({ length: 40 }, (_, i) => "excluded_" + i);
  await f.routes.mcpWrite("registered", version, {
    action: "update",
    id: "local",
    deniedTools,
  });
  assert.deepEqual(f.calls.at(-1)[1].edit.deniedTools, deniedTools);
  assert.throws(
    () =>
      checkedMcpEdit({
        action: "update",
        id: "local",
        deniedTools: [],
        enabledTools: [],
      }),
    /invalid_mcp_edit/,
  );
  assert.throws(
    () =>
      checkedMcpEdit({
        action: "update",
        id: "local",
        deniedTools: ["*", "same", "same"],
      }),
    /invalid_mcp_edit/,
  );
});

test("legacy empty allowlist does not implicitly opt in to default discovery", async () => {
  const f = fixture();
  f.settings({ version, servers: [{ ...local, enabledTools: [] }] });
  const state = await f.routes.mcpSettings("registered");
  assert.equal(Object.hasOwn(state.servers[0], "deniedTools"), false);
  await assert.rejects(
    () =>
      f.routes.mcpWrite("registered", version, {
        action: "setEnabled",
        id: "local",
        enabled: true,
      }),
    /mcp_tools_required/,
  );
  assert.equal(
    f.calls.some(([kind]) => kind === "confirm"),
    false,
  );
});

test("Google setup uses only the private login pipe before the first server projection", async () => {
  const f = fixture();
  const google = { clientId: "test-client", clientSecret: "private-fixture" };
  const pending = f.startPluginLogin(
    version,
    "clew_google_workspace",
    "google-workspace",
    google,
  );
  const { r, c, open } = f.launch();
  assert.deepEqual(f.calls, [
    [
      "login-private-pipe",
      {
        id: "clew_google_workspace",
        version,
        pluginId: "google-workspace",
        google,
      },
    ],
  ]);
  await open("https://accounts.google.com/o/oauth2/v2/auth?state=fixture");
  r.resolve({ authorized: true });
  c.resolve();
  await pending;
  assert.deepEqual(f.calls.at(-1), [
    "open-browser",
    "https://accounts.google.com",
  ]);
  assert.equal(
    JSON.stringify(f.calls.slice(1)).includes("private-fixture"),
    false,
  );
});

test("read-only trust requires an explicit boolean management action", () => {
  const edit = { action: "setTrustReadOnlyHints", id: "local", trusted: true };
  assert.deepEqual(checkedMcpEdit(edit), edit);
  assert.throws(() => checkedMcpEdit({ ...edit, trusted: "true" }));
  assert.throws(() => checkedMcpEdit({ ...edit, owner: "plugin:github" }));
});

test("one invalid MCP row remains visible without hiding healthy services", async () => {
  const h = fixture();
  h.settings({
    version,
    servers: [
      {
        ...local,
        id: "broken",
        transport: "streamable_http",
        configurationError: "invalid_configuration",
      },
      online,
    ],
  });
  const listing = await h.routes.mcpSettings(undefined);
  assert.equal(listing.servers.length, 2);
  assert.equal(listing.servers[0].configurationError, "invalid_configuration");
  assert.equal(listing.servers[1].httpOrigin, online.httpOrigin);
});

test("OAuth browser handoff accepts HTTPS intranet and explicit HTTP loopback only", () => {
  for (const url of [
    "http://localhost/auth?state=test",
    "http://127.0.0.1/auth?state=test",
    "http://[::1]/auth?state=test",
    "https://intranet/auth?state=test",
    "https://192.168.1.2/auth?state=test",
  ])
    assert.equal(checkedMcpAuthorizationUrl(url).href, url);
  for (const url of [
    "http://intranet/auth?state=test",
    "http://192.168.1.2/auth?state=test",
    "https://user:secret@example.test/auth?state=test",
    "file:///auth?state=test",
  ])
    assert.throws(() => checkedMcpAuthorizationUrl(url));
});
