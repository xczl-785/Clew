import type {
  ExternalPackage,
  ExternalSource,
  PluginSettings,
} from "../shared";
type Plugin = PluginSettings["items"][number];

export function githubSourcePinned(source: ExternalSource) {
  return (
    source.kind === "github" &&
    !!source.reference &&
    /^[a-f0-9]{40}$/i.test(source.reference)
  );
}

export function compareGithubUpdate(
  current: ExternalPackage,
  candidate: ExternalPackage,
) {
  if (
    current.id !== candidate.id ||
    !current.digest ||
    !candidate.digest ||
    current.source?.kind !== "github" ||
    candidate.source?.kind !== "github" ||
    current.source.repository !== candidate.source.repository ||
    current.source.reference !== candidate.source.reference ||
    current.source.subdirectory !== candidate.source.subdirectory
  )
    return "invalid";
  if (current.digest === candidate.digest) return "unchanged";
  return current.source.commit === candidate.source.commit
    ? "invalid"
    : "changed";
}

export function pluginNetworkFailure(error: unknown) {
  const value =
    error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "";
  if (
    /\b(?:McpAuthRequired|McpInsufficientScope|McpAccessDenied|plugin_auth_expired)\b/.test(
      value,
    )
  )
    return "服务拒绝了当前凭证或权限。请检查令牌或重新授权。";
  if (/\bMcpNoMatchingTools\b/.test(value))
    return "已连接服务，但没有找到所选工具。请检查工具类别与选择。";
  if (/\bMcpCatalogUnavailable\b/.test(value))
    return "服务返回的工具目录不完整或超过限制，暂时无法加载。";
  if (/\bMcpCatalogBudget\b/.test(value))
    return "当前会话的工具目录已达上限。请减少启用的工具。";
  if (/\bMcpInvalidSchema\b/.test(value))
    return "已连接服务，但 Clew 暂时无法识别所选工具的参数格式。";
  if (/\bMcpPartialTools\b/.test(value))
    return "可用工具已连接；部分所选工具未加载，请查看本页的工具说明。";
  if (/\bMcpUnavailable\b/.test(value))
    return "无法连接服务。请检查网络、代理或服务状态。";
  if (/\b(?:McpNetworkDns|oauth_network_dns)\b/.test(value))
    return "无法解析服务域名。请检查 DNS 设置后重试。";
  if (/\b(?:McpNetworkPublicDns|oauth_network_public_dns)\b/.test(value))
    return "DNS 未返回可校验的公网地址，未连接服务。请检查代理的 DNS 设置。";
  if (/\b(?:McpNetworkProxy|oauth_network_proxy)\b/.test(value))
    return "未能通过代理连接服务。请检查代理设置和兼容性后重试。";
  if (
    /\b(?:McpTimeout|oauth_timeout|plugin_fetch_timeout|github_device_timeout)\b/.test(
      value,
    )
  )
    return "连接或请求超时。请检查网络后重试。";
  if (/\bplugin_github_login_required\b/.test(value))
    return "请先在插件设置中登录 GitHub，再重试。";
  if (/\bplugin_github_access_denied\b/.test(value))
    return "GitHub 无法访问此仓库。请核对地址、仓库权限，或重新登录。";
  if (/\bgithub_browser_unavailable\b/.test(value))
    return "无法打开 GitHub 授权页。请检查默认浏览器设置后重试。";
  if (/\b(?:plugin_fetch_connection|github_device_unavailable)\b/.test(value))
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

export function pluginOverview(plugin: Plugin): Overview {
  if (plugin.cleanupPending || plugin.diagnostic === "plugin_cleanup_pending")
    return { text: "清理未完成", tone: "warning" };
  if (plugin.external?.packageReady === false)
    return { text: "待恢复插件包", tone: "warning" };

  if (plugin.enabled && plugin.google?.email && plugin.mcpStatus === "ready") {
    const google = plugin.google;
    const active = (key: string) =>
      plugin.options.some((o) => o.id === key && o.value === true);
    const services = (["drive", "gmail"] as const).filter(active);
    if (services.some((key) => !google[key]))
      return { text: "部分权限待授权", tone: "warning" };
    if (
      services.some(
        (key) => active(key + "_write") && google.writeState[key] !== "ready",
      )
    )
      return { text: "读取可用 · 写入待授权", tone: "warning" };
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
