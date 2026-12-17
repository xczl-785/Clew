import assert from "node:assert/strict";
import test from "node:test";
import {
  isPluginNetworkDenied,
  pluginNetworkFailure,
  pluginOverview,
  pluginGroups,
} from "../src/renderer/plugin-ux-surface.ts";

const builtin = (id, extra = {}) => ({
  id,
  name: id,
  description: "Documentation",
  installed: false,
  enabled: false,
  status: "not_installed",
  ...extra,
});

test("only exact host policy codes are recognized; provider or generic failures are not labeled denied", () => {
  assert(
    isPluginNetworkDenied(
      new Error("Error invoking remote method: plugin_network_denied"),
    ),
  );
  assert(!isPluginNetworkDenied("McpAccessDenied"));
  assert(isPluginNetworkDenied("plugin_network_denied"));
  assert(!isPluginNetworkDenied("oauth_http_denied"));
  assert(!isPluginNetworkDenied("oauth_policy_denied"));
  assert(
    !isPluginNetworkDenied(new Error("invalid_oauth_policy_denied_retry")),
  );
  assert(!isPluginNetworkDenied("upstream timed out"));
});

test("do not represent partial Google readiness as complete or write-ready without read evidence", () => {
  const base = builtin("google-workspace", {
    installed: true,
    enabled: true,
    status: "ready",
    mcpStatus: "ready",
    guided: {
      state: "ready",
      writeState: { drive: "scopeInsufficient", gmail: "recheck" },
    },
  });
  assert.equal(pluginOverview(base).text, "读取可用 · 写入待授权");
  assert.equal(
    pluginOverview({
      ...base,
      guided: {
        state: "ready",
        writeState: { drive: "writable", gmail: "recheck" },
      },
    }).text,
    "读取可用 · 写入待检测",
  );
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

test("a policy block is not provider failure, but credential repair remains the primary status", () => {
  const base = builtin("context7", {
    installed: true,
    enabled: true,
    status: "error",
    diagnostic: "plugin_network_denied",
    mcp: { transport: "streamable_http" },
  });
  assert.deepEqual(pluginOverview(base), {
    text: "项目禁止联网",
    tone: "warning",
  });
  assert.equal(
    pluginOverview({ ...base, status: "needs_setup" }, true).text,
    "待配置",
  );
  assert.equal(
    pluginOverview(
      { ...base, status: "connected", diagnostic: undefined },
      true,
    ).text,
    "项目禁止联网",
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
    pluginGroups([context7, github, external], "", false).catalog,
    [github],
  );
  assert.deepEqual(
    pluginGroups([context7, github, external], "", true).installed,
    [context7, external],
  );
  assert.equal(pluginGroups([github], "", true).empty, "first_install");
  assert.equal(pluginGroups([github], "other", false).empty, "no_matches");
  assert.deepEqual(pluginGroups([external], "NOTES", false).installed, [
    external,
  ]);
  assert.deepEqual(
    pluginGroups(
      [builtin("translated", { descriptionZh: "会话" })],
      "会话",
      false,
    ).catalog.map((p) => p.id),
    ["translated"],
  );
});

test("network diagnostic copy is categorical, safe and distinct from explicit project policy", () => {
  assert.match(pluginNetworkFailure("McpNetworkDns"), /解析服务域名/);
  assert.match(pluginNetworkFailure("oauth_network_public_dns"), /未连接服务/);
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
  assert.equal(pluginNetworkFailure("plugin_network_denied"), undefined);
  assert.equal(pluginNetworkFailure("McpUnavailable"), undefined);
  assert.equal(pluginNetworkFailure("unsupported_McpNetworkProxy"), undefined);
});
