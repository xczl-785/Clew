import type { PluginSettings } from "../shared";
type Plugin = PluginSettings["items"][number];

export function isPluginNetworkDenied(error: unknown) {
  return /\bplugin_network_denied\b/.test(
    error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "",
  );
}

export function pluginNetworkFailure(error: unknown) {
  const value =
    error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "";
  if (/\b(?:McpNetworkDns|oauth_network_dns)\b/.test(value))
    return "无法解析服务域名。请检查 DNS 设置后重试。";
  if (/\b(?:McpNetworkPublicDns|oauth_network_public_dns)\b/.test(value))
    return "DNS 未返回可校验的公网地址，未连接服务。请检查代理的 DNS 设置。";
  if (/\b(?:McpNetworkProxy|oauth_network_proxy)\b/.test(value))
    return "未能通过代理连接服务。请检查代理设置和兼容性后重试。";
  if (/\b(?:McpTimeout|oauth_timeout|plugin_fetch_timeout)\b/.test(value))
    return "连接或请求超时。请检查网络后重试。";
  if (/\bplugin_fetch_connection\b/.test(value))
    return "无法连接到 GitHub。请检查网络或代理后重试。";
  return undefined;
}

type Overview = { text: string; tone?: "positive" | "warning" };
const overview: Record<Plugin["status"], Overview> = {
  not_installed: { text: "未安装" },
  enabled: { text: "已启用", tone: "positive" },
  connected: { text: "已连接", tone: "positive" },
  ready: { text: "已就绪", tone: "positive" },
  disabled: { text: "已停用" },
  error: { text: "连接有问题", tone: "warning" },
  needs_setup: { text: "待配置", tone: "warning" },
  auth_expired: { text: "授权已失效", tone: "warning" },
};

export function pluginOverview(
  plugin: Plugin,
  networkDenied = false,
): Overview {
  if (plugin.cleanupPending || plugin.diagnostic === "plugin_cleanup_pending")
    return { text: "清理未完成", tone: "warning" };
  if (plugin.external?.packageReady === false)
    return { text: "待恢复插件包", tone: "warning" };
  if (
    plugin.enabled &&
    plugin.mcp?.transport === "streamable_http" &&
    plugin.status !== "needs_setup" &&
    plugin.status !== "auth_expired" &&
    (networkDenied || isPluginNetworkDenied(plugin.diagnostic))
  ) {
    return { text: "项目禁止联网", tone: "warning" };
  }
  if (
    plugin.enabled &&
    plugin.guided?.state === "ready" &&
    plugin.mcpStatus === "ready"
  ) {
    const writes = Object.values(plugin.guided.writeState);
    if (writes.includes("scopeInsufficient"))
      return { text: "读取可用 · 写入待授权", tone: "warning" };
    if (writes.includes("recheck"))
      return { text: "读取可用 · 写入待检测", tone: "warning" };
  }
  return overview[plugin.status];
}

export function isPluginInstalled(item: Plugin) {
  return item.installed || !!item.cleanupPending;
}

export function pluginGroups(
  items: Plugin[],
  query: string,
  installedOnly: boolean,
) {
  const needle = query.trim().toLocaleLowerCase();
  const visible = items.filter(
    (item) =>
      !needle ||
      [
        item.name,
        item.description,
        item.descriptionZh ?? "",
        item.mcp?.id ?? "",
        ...(item.external?.services.map((service) => service.id) ?? []),
      ].some((value) => value.toLocaleLowerCase().includes(needle)),
  );
  const installed = visible.filter(isPluginInstalled);
  // Catalog identity, not lifecycle state, owns the row's position.
  const builtin = visible.filter((item) => !item.external);
  const external = installed.filter((item) => !!item.external);
  const empty =
    needle &&
    !(installedOnly ? installed.length : builtin.length + external.length)
      ? "no_matches"
      : installedOnly && !installed.length
        ? "first_install"
        : undefined;
  return { installed, builtin, external, empty };
}
