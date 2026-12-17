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

function isInstalled(item: Plugin) {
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
  const installed = visible.filter(isInstalled);
  const catalog = installedOnly
    ? []
    : visible.filter((item) => !isInstalled(item) && !item.external);
  const empty =
    needle && !installed.length && !catalog.length
      ? "no_matches"
      : !needle && !installed.length
        ? "first_install"
        : undefined;
  return { installed, catalog, empty };
}
