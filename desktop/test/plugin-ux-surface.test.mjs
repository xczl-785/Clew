import assert from "node:assert/strict";
import test from "node:test";
import {
  compareGithubUpdate,
  githubSourcePinned,
  pluginNetworkFailure,
  pluginOverview,
  pluginCheckBlocked,
  pluginGroups,
} from "../src/renderer/plugin-ux-surface.ts";

test("GitHub update checks compare package content and require a consistent source", () => {
  const source = {
    kind: "github",
    repository: "https://github.com/org/example",
    commit: "one",
  };
  const current = { id: "example", digest: "a", source, version: "2" };
  const head = { ...current, source: { ...source, commit: "two" } };
  const changed = { ...head, digest: "b", version: "1" };
  assert.equal(compareGithubUpdate(current, current), "unchanged");
  assert.equal(compareGithubUpdate(current, head), "unchanged");
  assert.equal(compareGithubUpdate(current, changed), "changed");
  for (const mismatch of [
    { id: "other" },
    { digest: undefined },
    { source },
    { source: { ...head.source, reference: "release/other" } },
    { source: { kind: "local" } },
    {
      source: {
        ...head.source,
        repository: "https://github.com/other/example",
      },
    },
  ])
    assert.equal(
      compareGithubUpdate(current, { ...changed, ...mismatch }),
      "invalid",
    );
});

test("only a requested immutable GitHub ref is treated as pinned", () => {
  const source = { kind: "github", commit: "a".repeat(40) };
  assert.equal(githubSourcePinned(source), false);
  assert.equal(
    githubSourcePinned({ ...source, reference: "release/one" }),
    false,
  );
  assert.equal(
    githubSourcePinned({ ...source, reference: source.commit }),
    true,
  );
});

const builtin = (id, extra = {}) => ({
  id,
  name: id,
  description: "Documentation",
  installed: false,
  enabled: false,
  status: "not_installed",
  ...extra,
});

test("plugin status and connection actions reflect the actual recovery path", () => {
  const github = builtin("github", {
    installed: true,
    enabled: true,
    authKind: "githubDevice",
    githubDeviceLogin: true,
    status: "needs_setup",
  });
  assert.equal(pluginOverview(github).text, "待授权");
  assert.match(pluginCheckBlocked(github), /授权/);
  const loggedIn = {
    ...github,
    githubDeviceConnected: true,
    status: "enabled",
  };
  assert.equal(pluginCheckBlocked(loggedIn), undefined);
  for (const [diagnostic, text, blocked] of [
    ["McpNetworkProxy", "连接有问题", false],
    ["plugin_mcp_owner_conflict", "服务名冲突", true],
    ["plugin_mcp_package_invalid", "待修复", true],
    ["McpPartialTools", "部分工具可用", false],
  ]) {
    const item = {
      ...loggedIn,
      status: diagnostic === "McpPartialTools" ? "connected" : "error",
      diagnostic,
    };
    assert.equal(pluginOverview(item).text, text);
    assert.equal(!!pluginCheckBlocked(item), blocked);
  }
  const unreadable = { ...github, authorization: "unavailable" };
  assert.equal(pluginOverview(unreadable).text, "本机授权不可用");
  assert.equal(pluginCheckBlocked(unreadable), "本机授权不可用");
  assert.equal(
    pluginOverview({ ...loggedIn, skillStatus: "error" }).text,
    "待修复",
  );
  assert.equal(
    pluginCheckBlocked({ ...loggedIn, skillStatus: "error" }),
    undefined,
  );
  assert.equal(
    pluginOverview({ ...github, githubDeviceLogin: undefined }).text,
    "本机授权不可用",
  );
  assert.match(pluginNetworkFailure("McpAuthUnavailable"), /读取/);
  assert.match(pluginNetworkFailure("McpRunnerUnavailable"), /运行器/);
  assert.match(pluginNetworkFailure("McpProtocolError"), /兼容性/);
});

test("external package can be installed while one service needs attention", () => {
  const base = builtin("notes", {
    installed: true,
    enabled: true,
    status: "enabled",
  });
  for (const [service, text] of [
    [{ status: "launch_changed" }, "待确认启动命令"],
    [{ status: "needs_setup" }, "需要登录或凭证"],
    [{ status: "needs_setup", authorization: "unavailable" }, "本机授权不可用"],
    [{ status: "auth_expired" }, "授权已失效"],
  ]) {
    const item = {
      ...base,
      external: {
        packageReady: true,
        services: [{ status: "enabled" }, service],
      },
    };
    assert.equal(pluginOverview(item).text, text);
    assert.equal(
      pluginOverview({ ...item, enabled: false, status: "disabled" }).text,
      "已停用",
    );
  }
});

test("do not represent partial Google readiness as complete or write-ready without read evidence", () => {
  const base = builtin("google-workspace", {
    installed: true,
    enabled: true,
    status: "ready",
    mcpStatus: "ready",
    options: [
      { id: "drive_write", value: true },
      { id: "drive", value: true },
    ],
    google: {
      email: "test@example.invalid",
      drive: true,
      writeState: { drive: "needsAuthorization", gmail: "ready" },
    },
  });
  assert.equal(pluginOverview(base).text, "读取可用 · 写入待授权");
  assert.equal(
    pluginOverview({ ...base, mcpStatus: "needs_setup", status: "needs_setup" })
      .text,
    "待配置",
  );
  assert.equal(
    pluginOverview({ ...base, status: "disabled", enabled: false }).text,
    "已停用",
  );
});

test("all and installed filters have unique entries, explicit empty causes and search across names and translated capabilities", () => {
  const context7 = builtin("Context7", { installed: true });
  const github = builtin("GitHub");
  const external = builtin("pending", {
    external: { services: [{ id: "notes" }] },
    cleanupPending: true,
  });
  assert.deepEqual(
    pluginGroups([context7, github, external], "", false).builtin,
    [context7, github],
  );
  assert.deepEqual(
    pluginGroups([context7, github, external], "", true).installed,
    [context7, external],
  );
  assert.equal(pluginGroups([github], "", true).empty, "first_install");
  assert.equal(pluginGroups([github], "other", false).empty, "no_matches");
  assert.deepEqual(pluginGroups([external], "NOTES", false).external, [
    external,
  ]);
  assert.deepEqual(
    pluginGroups(
      [builtin("translated", { descriptionZh: "会话" })],
      "会话",
      false,
    ).builtin.map((p) => p.id),
    ["translated"],
  );
});

test("network diagnostic copy is categorical, safe and distinct from explicit project policy", () => {
  assert.match(pluginNetworkFailure("McpNetworkDns"), /解析服务域名/);
  assert.match(pluginNetworkFailure("oauth_network_public_dns"), /旧版网络规则/);
  assert.match(
    pluginNetworkFailure(
      new Error("IPC failure oauth_network_proxy private://do-not-show"),
    ),
    /通过代理/,
  );
  assert.doesNotMatch(
    pluginNetworkFailure(
      new Error("IPC failure oauth_network_proxy private://do-not-show"),
    ),
    /private|do-not-show/,
  );
  assert.match(pluginNetworkFailure("McpTimeout"), /超时/);
  assert.match(pluginNetworkFailure("plugin_fetch_timeout"), /超时/);
  assert.match(pluginNetworkFailure("plugin_fetch_connection"), /GitHub/);
  assert.match(
    pluginNetworkFailure(new Error("github_device_timeout")),
    /超时/,
  );
  assert.match(
    pluginNetworkFailure("github_device_unavailable"),
    /GitHub.*代理/,
  );
  assert.match(pluginNetworkFailure("github_browser_unavailable"), /浏览器/);
  assert.equal(pluginNetworkFailure("github_device_expired"), undefined);
  assert.match(
    pluginNetworkFailure("plugin_github_login_required"),
    /先.*登录 GitHub/,
  );
  assert.match(
    pluginNetworkFailure("plugin_github_access_denied"),
    /核对.*权限/,
  );
  assert.equal(pluginNetworkFailure("plugin_network_denied"), undefined);
  assert.match(pluginNetworkFailure("McpUnavailable"), /网络|代理/);
  assert.equal(pluginNetworkFailure("unsupported_McpNetworkProxy"), undefined);
});

test("builtin positions survive lifecycle changes and external packages never enter the catalog", () => {
  const ids = ["context7", "github", "notion", "google-workspace"];
  const items = ids.map((id) => builtin(id));
  const changed = items.map((item, index) => ({
    ...item,
    installed: index % 2 === 0,
    enabled: index % 2 === 0,
    status: index % 2 === 0 ? "enabled" : "not_installed",
  }));
  const external = builtin("workspace-notes", {
    installed: true,
    external: { services: [] },
  });
  assert.deepEqual(
    pluginGroups(items, "", false).builtin.map((p) => p.id),
    ids,
  );
  assert.deepEqual(
    pluginGroups([...changed, external], "", false).builtin.map((p) => p.id),
    ids,
  );
  assert.deepEqual(pluginGroups([...changed, external], "", false).external, [
    external,
  ]);
  assert.deepEqual(
    pluginGroups([...changed, external], "", true).installed.map((p) => p.id),
    ["context7", "notion", "workspace-notes"],
  );
  assert.equal(pluginGroups(items, "", false).empty, undefined);
  assert.equal(pluginGroups(items, "", true).empty, "first_install");
  assert.equal(pluginGroups(items, "context7", true).empty, "no_matches");
});

test("MCP discovery failures distinguish auth, transport, absent tools and schema", () => {
  assert.match(pluginNetworkFailure("McpAuthRequired"), /凭证/);
  assert.match(pluginNetworkFailure("McpUnavailable"), /无法连接服务/);
  assert.match(pluginNetworkFailure("McpNoMatchingTools"), /没有找到所选工具/);
  assert.match(pluginNetworkFailure("McpInvalidSchema"), /参数格式/);
  assert.doesNotMatch(
    pluginNetworkFailure("McpInvalidSchema"),
    /API Key|检查网络/,
  );
  assert.match(pluginNetworkFailure("McpPartialTools"), /部分所选工具未加载/);
});

test("catalog rejection does not blame token or network", () => {
  assert.match(pluginNetworkFailure("McpCatalogUnavailable"), /工具目录/);
});
